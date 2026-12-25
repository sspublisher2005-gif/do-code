//! Native OS sandbox primitives. This module is intentionally fail-closed:
//! every public entry point returns an error on platforms or configurations
//! where the required primitive cannot be established.
//!
//! Current status:
//!   - Windows: Job Object containment + AppContainer launch (zero capabilities =
//!     OS network deny) + sanitized minimal environment + suspended process
//!     creation implemented. No unprivileged primary-token API exists —
//!     PROC_THREAD_ATTRIBUTE_TOKEN is absent from the documented attribute
//!     table, and CreateProcessWithTokenW requires SeImpersonatePrivilege.
//!     Full adversarial proof is still pending; command execution stays
//!     disabled until `sandbox self-test` passes on a real disposable
//!     Windows runner.
//!   - Linux / macOS: the default workspace-allowlisted driver runs commands
//!     (env-scrubbed only, no OS jail); --sandbox/--mode strict wraps bwrap
//!     (Linux) or sandbox-exec (macOS) when present.

#[cfg(windows)]
use crate::error::{DocodeError, Result};

pub struct CommandOutcome {
    // Read only by the Windows self-test and caller; a non-Windows build
    // constructs the error path and never looks at them.
    #[allow(dead_code)]
    pub exit_code: u32,
    #[allow(dead_code)]
    pub timed_out: bool,
    pub output: String,
    #[allow(dead_code)]
    pub output_sha256: String,
    pub receipt: String,
    /// Relative path of the untruncated output log, when one was written.
    #[allow(dead_code)]
    pub log: Option<String>,
}

/// How much of the beginning of a child's output is kept verbatim.
pub const CAPTURE_HEAD_BYTES: usize = 256 * 1024;
/// How much of the end is kept verbatim.
pub const CAPTURE_TAIL_BYTES: usize = 768 * 1024;

/// Feed one chunk into the two-ended capture: the head fills first, then a
/// sliding window keeps the newest bytes. The first error in a large log is
/// usually the root cause and the last lines are the verdict; tail-only
/// capture kept the verdict and threw the cause away.
pub fn capture_chunk(head: &mut Vec<u8>, tail: &mut Vec<u8>, total: &mut u64, chunk: &[u8]) {
    *total += chunk.len() as u64;
    let mut rest = chunk;
    if head.len() < CAPTURE_HEAD_BYTES {
        let take = (CAPTURE_HEAD_BYTES - head.len()).min(rest.len());
        head.extend_from_slice(&rest[..take]);
        rest = &rest[take..];
    }
    if rest.is_empty() {
        return;
    }
    if rest.len() >= CAPTURE_TAIL_BYTES {
        tail.clear();
        tail.extend_from_slice(&rest[rest.len() - CAPTURE_TAIL_BYTES..]);
        return;
    }
    let overflow = (tail.len() + rest.len()).saturating_sub(CAPTURE_TAIL_BYTES);
    if overflow > 0 {
        tail.drain(..overflow);
    }
    tail.extend_from_slice(rest);
}

/// Join the kept ends. Nothing dropped means the exact bytes, no marker and no
/// duplication; otherwise one ASCII line stands in for the dropped middle.
/// Returns the bytes and whether anything was dropped.
fn assemble_capture(head: &[u8], tail: &[u8], total: u64) -> (Vec<u8>, bool) {
    let captured = head.len() + tail.len();
    let mut bytes = Vec::with_capacity(captured + 32);
    let total = usize::try_from(total).unwrap_or(usize::MAX);
    if total <= captured {
        bytes.extend_from_slice(head);
        bytes.extend_from_slice(tail);
        return (bytes, false);
    }
    let elided = total - captured;
    bytes.extend_from_slice(head);
    bytes.extend_from_slice(format!("\n[... {elided} bytes elided ...]\n").as_bytes());
    bytes.extend_from_slice(tail);
    (bytes, true)
}

/// The directory an executable needs on the read grant so the loader can find
/// its runtime next to it (Python's DLLs sit beside `python.exe`). The bare
/// user profile and a drive root are never granted: that would hand the child
/// the whole machine and defeat the AppContainer.
#[cfg(any(windows, test))]
fn executable_read_root(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    let directory = exe.parent()?;
    // A drive root has no parent; granting it would expose the whole drive.
    directory.parent()?;
    // The bare user profile / home directory (or a drive root) is never
    // granted: that would hand the child the whole machine. Check both
    // Windows and Unix home variables so the rule is the same everywhere.
    for key in ["USERPROFILE", "HOME"] {
        if std::env::var_os(key)
            .map(std::path::PathBuf::from)
            .is_some_and(|home| home == directory)
        {
            return None;
        }
    }
    Some(directory.to_path_buf())
}

/// Environment variable names a child process may inherit. One list for the
/// AppContainer driver and for stdio MCP servers: credential variables
/// (OPENAI_API_KEY, GH_PAT, AWS_SESSION_TOKEN, ...) are never named here and
/// are therefore never inherited.
pub const ENV_ALLOWLIST: &[&str] = &[
    "SystemRoot",
    "SystemDrive",
    // TEMP and TMP are overridden by the sandbox driver to point at the
    // writable workspace so the child never touches the user's temp root.
    "PATHEXT",
    "COMPUTERNAME",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "PROCESSOR_REVISION",
    "OS",
    "NUMBER_OF_PROCESSORS",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "APPDATA",
    "PSModulePath",
    "PATH",
    // Unix equivalents: toolchains resolve ~/.cargo and ~/.rustup from HOME,
    // and output encoding follows LANG/LC_ALL. None of these are credentials.
    "HOME",
    "LANG",
    "LC_ALL",
    // A Developer Prompt supplies these; they name the compiler and linker
    // toolset, so the linker must receive them untouched.
    "LIB",
    "INCLUDE",
    "VCToolsInstallDir",
    "VCINSTALLDIR",
    "VSINSTALLDIR",
    "WindowsSdkDir",
    "WindowsSDKVersion",
];

#[cfg(windows)]
mod windows_impl {
    #![allow(dead_code)]
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Isolation::CreateAppContainerProfile;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Memory::{LMEM_FIXED, LocalAlloc};
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetExitCodeProcess,
        PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, TerminateProcess,
        WaitForSingleObject,
    };

    /// Conservative resource limits for a sandboxed child process tree.
    #[derive(Clone, Copy, Debug)]
    pub struct ResourceLimits {
        pub max_wall_time_ms: u32,
        pub max_memory_bytes: usize,
        pub max_processes: u32,
        pub max_output_bytes: usize,
    }

    impl Default for ResourceLimits {
        fn default() -> Self {
            Self {
                max_wall_time_ms: 120_000,
                max_memory_bytes: 512 * 1024 * 1024,
                max_processes: 64,
                max_output_bytes: 2 * 1024 * 1024,
            }
        }
    }

    /// A Job Object handle that kills all contained processes on drop.
    pub struct JobObject {
        handle: HANDLE,
    }

    impl JobObject {
        pub fn create(limits: ResourceLimits) -> Result<Self> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(DocodeError::Safety(
                    "CreateJobObjectW failed; cannot establish process containment.".into(),
                ));
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = 0x00002000 // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | 0x00000020 // JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | 0x00000008; // JOB_OBJECT_LIMIT_PROCESS_MEMORY
            info.BasicLimitInformation.ActiveProcessLimit = limits.max_processes;
            info.ProcessMemoryLimit = limits.max_memory_bytes;
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if ok == 0 {
                unsafe { CloseHandle(handle) };
                return Err(DocodeError::Safety(
                    "SetInformationJobObject failed; cannot enforce resource limits.".into(),
                ));
            }
            Ok(Self { handle })
        }

        pub fn assign(&self, process_handle: HANDLE) -> Result<()> {
            let ok = unsafe { AssignProcessToJobObject(self.handle, process_handle) };
            if ok == 0 {
                return Err(DocodeError::Safety(
                    "AssignProcessToJobObject failed; refusing to start unsandboxed process."
                        .into(),
                ));
            }
            Ok(())
        }

        pub fn handle(&self) -> HANDLE {
            self.handle
        }
    }

    impl Drop for JobObject {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe { CloseHandle(self.handle) };
            }
        }
    }

    /// Create (or reuse) the Do Code AppContainer profile and return its SID as a raw pointer.
    fn appcontainer_sid_ptr() -> Result<*mut std::ffi::c_void> {
        let name: Vec<u16> = "DocodeSandbox\0".encode_utf16().collect();
        let display: Vec<u16> = "Docode Sandbox\0".encode_utf16().collect();
        let desc: Vec<u16> = "Do Code sandbox container\0".encode_utf16().collect();
        let mut sid: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                display.as_ptr(),
                desc.as_ptr(),
                std::ptr::null(),
                0,
                &mut sid,
            )
        };
        // S_OK (0) or APPCONTAINER_PROFILE_ALREADY_EXISTS (HRESULT 0x800700B7 = -2147024713).
        if hr != 0 && hr != -2147024713_i32 {
            return Err(DocodeError::Safety(format!(
                "CreateAppContainerProfile failed (hr=0x{hr:08x})."
            )));
        }
        if sid.is_null() {
            // Profile already existed; derive its SID.
            let mut derived: *mut std::ffi::c_void = std::ptr::null_mut();
            let hr = unsafe {
                windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName(
                    name.as_ptr(),
                    &mut derived,
                )
            };
            if hr != 0 {
                return Err(DocodeError::Safety(format!(
                    "DeriveAppContainerSidFromAppContainerName failed (hr=0x{hr:08x})."
                )));
            }
            sid = derived;
        }
        Ok(sid)
    }

    /// The child of `path` below the first ancestor named `marker`.
    /// `...\VC\Tools\MSVC\14.44\bin\Hostx64\x64` + "MSVC" -> `...\14.44.35207`.
    fn child_directory_below(path: &std::path::Path, marker: &str) -> Option<std::path::PathBuf> {
        let parts: Vec<&std::path::Path> = path.ancestors().collect();
        for (index, ancestor) in parts.iter().enumerate() {
            let Some(name) = ancestor.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.eq_ignore_ascii_case(marker) {
                continue;
            }
            return index
                .checked_sub(1)
                .and_then(|child| parts.get(child))
                .map(|path| path.to_path_buf());
        }
        None
    }

    /// The subdirectory whose name is the highest dotted-numeric version, e.g.
    /// the newest `14.44.35207` under `VC\Tools\MSVC`. Non-numeric names such as
    /// `Current` are ignored.
    fn newest_directory(parent: &std::path::Path) -> Option<std::path::PathBuf> {
        fn version(path: &std::path::Path) -> Option<Vec<u64>> {
            let name = path.file_name()?.to_str()?;
            name.split('.')
                .map(|part| part.parse::<u64>().ok())
                .collect::<Option<Vec<u64>>>()
        }
        std::fs::read_dir(parent)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .filter_map(|path| version(&path).map(|version| (version, path)))
            .max_by(|left, right| left.0.cmp(&right.0))
            .map(|(_, path)| path)
    }

    /// The MSVC linker directory and the library directories it needs. Both are
    /// read-only inputs; only the child's PATH and LIB have to name them.
    struct Toolchain {
        linker_dir: std::path::PathBuf,
        libraries: Vec<std::path::PathBuf>,
    }

    fn program_files_roots() -> Vec<std::path::PathBuf> {
        ["ProgramFiles(x86)", "ProgramFiles"]
            .iter()
            .filter_map(std::env::var_os)
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_dir())
            .collect()
    }

    /// Toolset directories (`...\VC\Tools\MSVC\<ver>`) found without a Developer
    /// Prompt: the install layout under Program Files first, then
    /// `VCToolsInstallDir`, then PATH (a Developer Prompt puts the linker's own
    /// directory there).
    fn msvc_toolsets() -> Vec<std::path::PathBuf> {
        let mut toolsets: Vec<std::path::PathBuf> = Vec::new();
        for root in program_files_roots() {
            let visual_studio = root.join("Microsoft Visual Studio");
            let Some(year) = newest_directory(&visual_studio) else {
                continue;
            };
            let Ok(editions) = std::fs::read_dir(year) else {
                continue;
            };
            for edition in editions.flatten() {
                let msvc = edition.path().join("VC").join("Tools").join("MSVC");
                if let Some(toolset) = newest_directory(&msvc) {
                    toolsets.push(toolset);
                }
            }
        }
        if let Some(value) = std::env::var_os("VCToolsInstallDir") {
            toolsets.push(std::path::PathBuf::from(value));
        }
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path) {
                if let Some(toolset) = child_directory_below(&dir, "MSVC") {
                    toolsets.push(toolset);
                }
            }
        }
        let mut unique: Vec<std::path::PathBuf> = Vec::new();
        for toolset in toolsets {
            if !unique.contains(&toolset) {
                unique.push(toolset);
            }
        }
        unique
    }

    fn windows_sdk_roots() -> Vec<std::path::PathBuf> {
        let mut roots: Vec<std::path::PathBuf> = Vec::new();
        if let Some(value) = std::env::var_os("WindowsSdkDir") {
            roots.push(std::path::PathBuf::from(value));
        }
        for root in program_files_roots() {
            let sdk = root.join("Windows Kits").join("10");
            if sdk.is_dir() {
                roots.push(sdk);
            }
        }
        roots
    }

    /// Inside the AppContainer `rustc` discovers neither the MSVC linker nor its
    /// libraries, so the child needs the linker directory on PATH and the
    /// MSVC/Windows SDK lib directories in LIB. Without this a sandboxed
    /// `cargo test` fails with "linker `link.exe` not found" or
    /// "LNK1181: cannot open input file 'kernel32.lib'".
    fn find_toolchain() -> Option<Toolchain> {
        let arch = if cfg!(target_arch = "x86_64") {
            "x64"
        } else {
            "x86"
        };
        let host = if cfg!(target_arch = "x86_64") {
            "Hostx64"
        } else {
            "Hostx86"
        };
        let mut linker_dir = None;
        let mut libraries: Vec<std::path::PathBuf> = Vec::new();
        for toolset in msvc_toolsets() {
            let bin = toolset.join("bin").join(host).join(arch);
            let lib = toolset.join("lib").join(arch);
            if linker_dir.is_none() && bin.join("link.exe").is_file() && lib.is_dir() {
                linker_dir = Some(bin);
                libraries.push(lib);
            }
        }
        let linker_dir = linker_dir?;
        for sdk in windows_sdk_roots() {
            let Some(version) = newest_directory(&sdk.join("Lib")) else {
                continue;
            };
            for part in ["um", "ucrt"] {
                let lib = version.join(part).join(arch);
                if lib.is_dir() {
                    libraries.push(lib);
                }
            }
            break;
        }
        Some(Toolchain {
            linker_dir,
            libraries,
        })
    }

    /// Sanitized environment block for the child: "KEY=VALUE" pairs, each
    /// null-terminated, list terminated by an extra null. Allowlist only:
    /// SystemRoot/TEMP/TMP/SystemDrive + runtime essentials that AppContainer
    /// needs to spawn without ERROR 203.
    pub fn sanitized_environment(workspace: &std::path::Path) -> Vec<u16> {
        let mut block: Vec<u16> = Vec::new();
        let toolchain = find_toolchain();
        for key in super::ENV_ALLOWLIST {
            if let Ok(value) = std::env::var(key) {
                if crate::redaction::redact(&value) != value {
                    continue;
                }
                let value = match (*key, &toolchain) {
                    ("PATH", Some(toolchain)) if value.is_empty() => {
                        toolchain.linker_dir.display().to_string()
                    }
                    ("PATH", Some(toolchain)) => {
                        format!("{value};{}", toolchain.linker_dir.display())
                    }
                    _ => value,
                };
                block.extend(format!("{key}={value}").encode_utf16());
                block.push(0);
            }
        }
        let ws = workspace.to_string_lossy();
        for key in ["TEMP", "TMP"] {
            block.extend(format!("{key}={ws}").encode_utf16());
            block.push(0);
        }
        let ws_line = format!("DOCODE_WORKSPACE={}", workspace.display());
        block.extend(ws_line.encode_utf16());
        block.push(0);
        // A Developer Prompt already exported LIB; that value passed through
        // above and must not be replaced. Otherwise name the discovered
        // libraries, because `rustc` adds no /LIBPATH inside the AppContainer.
        if std::env::var_os("LIB").is_none() {
            let libraries = toolchain
                .as_ref()
                .map(|toolchain| {
                    toolchain
                        .libraries
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(";")
                })
                .unwrap_or_default();
            if !libraries.is_empty() {
                block.extend(format!("LIB={libraries}").encode_utf16());
                block.push(0);
            }
        } // In-sandbox marker so the hidden `docode sandbox probe` subcommand
        // can distinguish "running inside the AppContainer" from
        // "an end user invoked it on their machine".
        block.extend("DOCODE_PROBE_VIA_SANDBOX=1".encode_utf16());
        block.push(0);
        block.push(0); // double-null terminator
        block
    }

    /// Run a command inside the qualified sandbox with the project visible
    /// read-only (source, target/ writable), network denied, hard timeout.
    pub fn run_contained_in_project(
        root: &std::path::Path,
        argv: &[String],
        timeout_ms: u32,
        working_dir: &std::path::Path,
    ) -> crate::error::Result<super::CommandOutcome> {
        use crate::error::DocodeError;
        if argv.is_empty() {
            return Err(DocodeError::Message(
                "process.run requires a non-empty argv".into(),
            ));
        }
        let exe = if argv[0].contains('\\') || argv[0].contains('/') {
            if std::path::Path::new(&argv[0]).exists() {
                argv[0].clone()
            } else {
                return Err(DocodeError::Message(format!(
                    "executable not found: {}",
                    argv[0]
                )));
            }
        } else {
            crate::which_exe(&argv[0]).ok_or_else(|| {
                DocodeError::Message(format!("executable not found in PATH: {}", argv[0]))
            })?
        };
        let limits = ResourceLimits {
            max_wall_time_ms: timeout_ms,
            ..Default::default()
        };
        let job = JobObject::create(limits)?;
        let home = crate::storage::ensure_project_home(root)?;
        let workspace_parent = home.join("sandbox");
        // The untruncated stream lands on disk before the child starts: a capped
        // capture alone cannot show the first error of a large log.
        let log_directory = home.join("tool-output");
        crate::storage::ensure_private_dir(&log_directory)?;
        let log_name = format!("process-{}.log", uuid::Uuid::new_v4());
        let log_file = std::fs::File::create(log_directory.join(&log_name)).ok();
        let log_relative = log_file
            .as_ref()
            .map(|_| format!(".docode/tool-output/{log_name}"));
        let mut read_roots = vec![root.to_path_buf()];
        let mut best_effort_read_roots: Vec<std::path::PathBuf> = Vec::new();
        // The executable's own directory: an interpreter cannot start without
        // the runtime that sits next to it (python.exe under %LOCALAPPDATA%
        // failed with 0xC0000135 = STATUS_DLL_NOT_FOUND).
        if let Some(directory) = executable_read_root(std::path::Path::new(&exe)) {
            best_effort_read_roots.push(directory);
        }
        // The toolchain is outside the project: without it `rustc`/`cargo`
        // cannot even start (rustup exits 183 when it cannot see its home),
        // which makes "run your test" impossible. Rustup holds toolchains and
        // no credentials, so it is read-only granted.
        if let Some(rustup) = std::env::var_os("RUSTUP_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE").map(|p| std::path::PathBuf::from(p).join(".rustup"))
            })
            .filter(|path| path.is_dir())
        {
            read_roots.push(rustup);
        }
        let mut write_roots = vec![root.join("target"), root.join(".docode").join("scratch")];
        if let Some(cargo_home) = std::env::var_os("CARGO_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE").map(|p| std::path::PathBuf::from(p).join(".cargo"))
            })
        {
            let registry = cargo_home.join("registry");
            let git = cargo_home.join("git");
            if registry.is_dir() {
                write_roots.push(registry);
            }
            if git.is_dir() {
                write_roots.push(git);
            }
        }
        // A fresh checkout has no Cargo.lock, and `cargo test` must write one
        // without making the project source writable.
        // shortcut: NTFS has no per-file create right, so the root gets
        // FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY only when it is a cargo project
        // (new names can be created, existing files and subdirs stay read-only).
        // Upgrade to a per-run scratch checkout when the driver gains one.
        let mut write_files: Vec<std::path::PathBuf> = Vec::new();
        let mut create_roots: Vec<std::path::PathBuf> = Vec::new();
        if root.join("Cargo.toml").is_file() {
            create_roots.push(root.to_path_buf());
            let lockfile = root.join("Cargo.lock");
            if lockfile.is_file() {
                write_files.push(lockfile);
            }
        }
        let access = SandboxAccess {
            read_roots: &read_roots,
            best_effort_read_roots: &best_effort_read_roots,
            write_roots: &write_roots,
            write_files: &write_files,
            create_roots: &create_roots,
            cwd: Some(working_dir),
        };
        let (proc_handle, thread_handle, _pid, workspace, stdout_pipe) =
            spawn_suspended(&exe, &argv[1..], limits, &job, &workspace_parent, &access)?;
        let wait = wait_for_completion(
            proc_handle,
            thread_handle,
            timeout_ms,
            &job,
            stdout_pipe,
            log_file,
        );
        let _ = std::fs::remove_dir_all(&workspace);
        let (exit_code, timed_out, output, truncated) = wait?;
        // What the model sees is redacted; the log must not become the one place
        // a secret survives, so redact it once the stream has closed.
        if log_relative.is_some() {
            let path = log_directory.join(&log_name);
            if let Ok(bytes) = std::fs::read(&path) {
                let full = crate::redaction::redact(&String::from_utf8_lossy(&bytes));
                let _ = std::fs::write(&path, full);
            }
        }
        let text = String::from_utf8_lossy(&output).into_owned();
        let redacted = crate::redaction::redact(&text);
        let output_sha256 = crate::storage::sha256(&output);
        let receipt = serde_json::json!({
            "tool": "process.run",
            "argv": argv,
            "cwd": working_dir.display().to_string(),
            "exit_code": exit_code,
            "timed_out": timed_out,
            "output_sha256": output_sha256,
            "output_bytes": output.len(),
            "output_log": log_relative,
            "output_truncated": truncated,
            "patch_hash": serde_json::Value::Null,
            "writable_roots": write_roots,
            "driver": "APPCONTAINER_WINDOWS",
            "sandbox": "appcontainer-windows",
            "timestamp": crate::storage::timestamp(),
        })
        .to_string();
        let _ = crate::audit::append(
            root,
            "process.run",
            if exit_code == 0 && !timed_out {
                "succeeded"
            } else {
                "failed"
            },
            std::collections::BTreeMap::from([
                ("argv".into(), serde_json::json!(argv)),
                ("exitCode".into(), serde_json::json!(exit_code)),
                ("timedOut".into(), serde_json::json!(timed_out)),
                ("outputSha256".into(), serde_json::json!(output_sha256)),
                ("receipt".into(), serde_json::json!(receipt)),
            ]),
        );
        Ok(super::CommandOutcome {
            exit_code,
            timed_out,
            output: redacted,
            output_sha256,
            receipt,
            log: log_relative,
        })
    }
    /// Create the private disposable workspace for one sandbox run: a fresh
    /// directory under the project's `.docode/sandbox/` directory whose DACL
    /// grants the container SID full control, protected so nothing broad is
    /// inherited. This is the only directory the sandboxed process can write.
    ///
    /// Located under the project instead of %TEMP%: some hardened Windows
    /// images deny AppContainer traversal on temp roots, which makes any
    /// %TEMP%-based workspace unusable there.
    /// Add (never replace) an ACE granting the container SID access to `path`.
    /// Idempotent: adding the same ACE twice is harmless. Grants are left in
    /// place on purpose — they are scoped to this machine's docode AppContainer
    /// SID, so only processes this binary launches can use them.
    pub fn grant_container_access(
        container_sid: *mut std::ffi::c_void,
        path: &std::path::Path,
        mask: u32,
        recursive: bool,
    ) -> Result<()> {
        use windows_sys::Win32::Security::Authorization::{
            EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT,
            SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
        };
        use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
        let mut wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let trustee = TRUSTEE_W {
            pMultipleTrustee: std::ptr::null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: container_sid as *mut _,
        };
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: mask,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: if recursive { 0x3 } else { 0x0 },
            Trustee: trustee,
        };
        // ADD the container ACE to the existing DACL instead of replacing it:
        // the child token carries the user SID alongside the container SID,
        // and keeping the existing ACEs (owner/SYSTEM/user) avoids the
        // elevated-runner case where a container-only DACL denied the child's
        // own cwd.
        let mut current_sd: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut current_dacl: *mut windows_sys::Win32::Security::ACL = std::ptr::null_mut();
        let get_err = unsafe {
            GetNamedSecurityInfoW(
                wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut current_dacl,
                std::ptr::null_mut(),
                &mut current_sd,
            )
        };
        if get_err != 0 {
            return Err(DocodeError::Safety(format!(
                "GetNamedSecurityInfoW (grant read) failed for {} (err={get_err}).",
                path.display()
            )));
        }
        // Idempotent: skip only when an EXPLICIT allow ACE already grants at
        // least `mask`. An inherited ACE is not enough: the read grant on the
        // project root is recursive, so `target/` inherits read-only, and a
        // SID-only check then refused to widen it to write. That silently left
        // `cargo test` unable to write build output.
        let mut already = false;
        if !current_dacl.is_null() {
            let mut size_info: windows_sys::Win32::Security::ACL_SIZE_INFORMATION =
                unsafe { std::mem::zeroed() };
            let ok = unsafe {
                windows_sys::Win32::Security::GetAclInformation(
                    current_dacl,
                    (&mut size_info as *mut windows_sys::Win32::Security::ACL_SIZE_INFORMATION)
                        .cast(),
                    std::mem::size_of::<windows_sys::Win32::Security::ACL_SIZE_INFORMATION>()
                        as u32,
                    windows_sys::Win32::Security::AclSizeInformation,
                )
            };
            if ok != 0 {
                for i in 0..size_info.AceCount {
                    let mut ace_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
                    if unsafe {
                        windows_sys::Win32::Security::GetAce(current_dacl, i, &mut ace_ptr)
                    } != 0
                        && !ace_ptr.is_null()
                    {
                        // The SID sits at the tail of an access-allowed ACE.
                        let ace =
                            ace_ptr as *const windows_sys::Win32::Security::ACCESS_ALLOWED_ACE;
                        let sid = unsafe { &(*ace).SidStart as *const _ as *mut std::ffi::c_void };
                        if !sid.is_null()
                            && unsafe {
                                windows_sys::Win32::Security::EqualSid(sid, container_sid) != 0
                            }
                        {
                            // ACCESS_ALLOWED_ACE_TYPE = 0.
                            let allowed = unsafe { (*ace).Header.AceType == 0 };
                            let explicit = unsafe {
                                (*ace).Header.AceFlags
                                    & windows_sys::Win32::Security::INHERITED_ACE as u8
                                    == 0
                            };
                            if allowed && explicit && unsafe { (*ace).Mask & mask } == mask {
                                already = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
        if already {
            unsafe { LocalFree(current_sd) };
            return Ok(());
        }
        let mut new_dacl: *mut windows_sys::Win32::Security::ACL = std::ptr::null_mut();
        let hr = unsafe { SetEntriesInAclW(1, &entry, current_dacl, &mut new_dacl) };
        if hr != 0 || new_dacl.is_null() {
            unsafe { LocalFree(current_sd) };
            return Err(DocodeError::Safety(format!(
                "SetEntriesInAclW (grant) failed for {} (hr={hr}).",
                path.display()
            )));
        }
        let err = unsafe {
            SetNamedSecurityInfoW(
                wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                new_dacl,
                std::ptr::null_mut(),
            )
        };
        unsafe {
            LocalFree(new_dacl as *mut _);
            LocalFree(current_sd);
        }
        if err != 0 {
            return Err(DocodeError::Safety(format!(
                "SetNamedSecurityInfoW (grant) failed for {} (err={err}).",
                path.display()
            )));
        }
        Ok(())
    }

    pub fn create_container_workspace(
        container_sid: *mut std::ffi::c_void,
        parent: &std::path::Path,
    ) -> Result<std::path::PathBuf> {
        // Parent (e.g. .docode/sandbox/) must exist and be private before use.
        crate::storage::ensure_private_dir(parent)?;
        let dir = parent.join(format!("run-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&dir).map_err(|e| crate::error::io_error(&dir, e))?;
        if let Err(error) = grant_container_access(container_sid, &dir, 0x1F01FF, true) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
        Ok(dir)
    }

    ///   1. restricted token (no privileges) — defense in depth,
    ///   2. AppContainer SID with ZERO capabilities → OS-enforced network deny
    ///      (no internetClient capability granted) and filesystem deny-by-default,
    ///   3. sanitized minimal environment (no secrets inherited),
    ///   4. Job Object assigned BEFORE resume with kill-on-close.
    ///
    /// Any failure before resume terminates the child and returns an error.
    /// Returns the handles plus the private disposable workspace path — the
    /// caller owns cleanup (`remove_dir_all`) once the child exits.
    /// Host paths the sandboxed child may reach. Anything not listed is denied
    /// by the AppContainer token — there is no ambient access to the machine.
    pub struct SandboxAccess<'a> {
        /// Read + execute, recursive. The project source lives here.
        pub read_roots: &'a [std::path::PathBuf],
        /// Read + execute, recursive, best effort. OS-protected directories
        /// (`C:\Windows\system32`) refuse a DACL edit and already grant read to
        /// application packages; a failed widening must not fail the run.
        pub best_effort_read_roots: &'a [std::path::PathBuf],
        /// Read + write, recursive. Build output, dependency caches, temp.
        pub write_roots: &'a [std::path::PathBuf],
        /// Read + write on single files. A lockfile cargo rewrites in place.
        pub write_files: &'a [std::path::PathBuf],
        /// Create-only, non-recursive: new names may appear (a fresh
        /// `Cargo.lock`) while existing files and subdirectories stay read-only.
        pub create_roots: &'a [std::path::PathBuf],
        /// Working directory; defaults to the private workspace.
        pub cwd: Option<&'a std::path::Path>,
    }

    /// `FILE_GENERIC_READ | FILE_GENERIC_EXECUTE`.
    const READ_EXECUTE: u32 = 0x0012_00A9;
    /// `FILE_ALL_ACCESS`.
    const FULL_CONTROL: u32 = 0x001F_01FF;
    /// `FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY`: create new entries only.
    const CREATE_ONLY: u32 = 0x0000_0006;

    pub fn spawn_suspended(
        exe: &str,
        args: &[String],
        _limits: ResourceLimits,
        job: &JobObject,
        workspace_parent: &std::path::Path,
        access: &SandboxAccess<'_>,
    ) -> Result<(HANDLE, HANDLE, u32, std::path::PathBuf, HANDLE)> {
        use windows_sys::Win32::Security::SECURITY_CAPABILITIES;
        use windows_sys::Win32::System::Threading::{
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            STARTUPINFOEXW, UpdateProcThreadAttribute,
        };

        // 1. KNOWN GAP: restricted primary token is not wired yet —
        // windows-sys 0.61 does not export PROC_THREAD_ATTRIBUTE_TOKEN. The
        // AppContainer SID (zero capabilities) plus Job Object plus the
        // workspace DACL carry the enforcement until it lands.

        // 2. AppContainer SID with zero capabilities (network denied by OS).
        let sid = appcontainer_sid_ptr()?;
        let sec_caps = SECURITY_CAPABILITIES {
            AppContainerSid: sid as *mut _,
            Capabilities: std::ptr::null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };

        // 3. Attribute list carrying the security-capabilities attribute.
        const ATTR_COUNT: usize = 1;
        let mut attr_size: usize = 0;
        unsafe {
            InitializeProcThreadAttributeList(
                std::ptr::null_mut(),
                ATTR_COUNT as u32,
                0,
                &mut attr_size,
            );
        }
        if attr_size == 0 {
            return Err(DocodeError::Safety(
                "InitializeProcThreadAttributeList size query failed; no process started.".into(),
            ));
        }
        let attr_list: *mut std::ffi::c_void = unsafe { LocalAlloc(LMEM_FIXED, attr_size) };
        if attr_list.is_null() {
            return Err(DocodeError::Safety(
                "allocating proc-thread attribute list failed; no process started.".into(),
            ));
        }
        let ok = unsafe {
            InitializeProcThreadAttributeList(attr_list, ATTR_COUNT as u32, 0, &mut attr_size)
        };
        if ok == 0 {
            unsafe { LocalFree(attr_list as _) };
            return Err(DocodeError::Safety(
                "InitializeProcThreadAttributeList failed; no process started.".into(),
            ));
        }
        let caps_value = &sec_caps as *const _ as *const core::ffi::c_void;
        let ok = unsafe {
            UpdateProcThreadAttribute(
                attr_list,
                0,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
                caps_value,
                std::mem::size_of::<SECURITY_CAPABILITIES>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            unsafe {
                DeleteProcThreadAttributeList(attr_list);
                LocalFree(attr_list as _);
            }
            return Err(DocodeError::Safety(
                "UpdateProcThreadAttribute (security capabilities) failed; sandbox cannot start."
                    .into(),
            ));
        }

        // 4. Extended startup info with the attribute list.
        let mut startup_info_ex: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup_info_ex.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup_info_ex.lpAttributeList = attr_list;

        // 5. Command line: structured argv, quoted, no shell interpolation.
        let mut cmd_line = format!("\"{exe}\"");
        for arg in args {
            cmd_line.push(' ');
            if arg.contains(' ') || arg.contains('"') {
                cmd_line.push('"');
                cmd_line.push_str(&arg.replace('"', "\\\""));
                cmd_line.push('"');
            } else {
                cmd_line.push_str(arg);
            }
        }
        let mut cmd_wide: Vec<u16> = cmd_line.encode_utf16().chain(std::iter::once(0)).collect();

        // 6. Private disposable workspace (granted to the container SID) and
        // a sanitized environment that names it. The explicit current
        // directory matters: with lpCurrentDirectory=NULL and a small custom
        // environment, CreateProcessW resolves the child's per-drive cwd from
        // hidden "=X:" entries the block does not carry and fails with
        // ERROR_ENVVAR_NOT_FOUND (203).
        let workspace = create_container_workspace(sid, workspace_parent)?;
        let grant_result: Result<()> = (|| {
            for root in access.read_roots {
                if root.exists() {
                    grant_container_access(sid, root, READ_EXECUTE, true)?;
                }
            }
            for root in access.best_effort_read_roots {
                if root.exists() {
                    let _ = grant_container_access(sid, root, READ_EXECUTE, true);
                }
            }
            for root in access.write_roots {
                if !root.exists() {
                    std::fs::create_dir_all(root).map_err(|e| crate::error::io_error(root, e))?;
                }
                grant_container_access(sid, root, FULL_CONTROL, true)?;
            }
            for file in access.write_files {
                if file.is_file() {
                    grant_container_access(sid, file, FULL_CONTROL, false)?;
                }
            }
            for root in access.create_roots {
                if root.is_dir() {
                    grant_container_access(sid, root, CREATE_ONLY, false)?;
                }
            }
            Ok(())
        })();
        if let Err(error) = grant_result {
            let _ = std::fs::remove_dir_all(&workspace);
            return Err(error);
        }
        let mut env_block = sanitized_environment(&workspace);
        // Strip the \\?\ verbatim prefix: legacy children (cmd.exe) treat it
        // as a UNC path and silently relocate their cwd to %SystemRoot%.
        let cwd_path = access.cwd.unwrap_or(&workspace);
        let cwd_plain = cwd_path.to_string_lossy();
        let cwd_plain = cwd_plain.strip_prefix(r"\\?\").unwrap_or(&cwd_plain);
        let mut cwd_wide: Vec<u16> = cwd_plain.encode_utf16().chain(std::iter::once(0)).collect();
        // 6b. Merged stdout/stderr pipe for the child. Without an explicit
        // inherited handle an AppContainer child has no console and the
        // runner sees NOTHING — every output assertion would be blind.
        let mut sec_attrs: SECURITY_ATTRIBUTES = unsafe { std::mem::zeroed() };
        sec_attrs.nLength = std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32;
        sec_attrs.bInheritHandle = 1;
        sec_attrs.lpSecurityDescriptor = std::ptr::null_mut();
        let mut stdout_read: HANDLE = std::ptr::null_mut();
        let mut stdout_write: HANDLE = std::ptr::null_mut();
        let pipe_ok = unsafe { CreatePipe(&mut stdout_read, &mut stdout_write, &sec_attrs, 0) };
        if pipe_ok == 0 {
            let _ = std::fs::remove_dir_all(&workspace);
            return Err(DocodeError::Safety(
                "CreatePipe failed; sandbox cannot capture child output.".into(),
            ));
        }
        startup_info_ex.StartupInfo.hStdOutput = stdout_write;
        startup_info_ex.StartupInfo.hStdError = stdout_write;
        startup_info_ex.StartupInfo.hStdInput = std::ptr::null_mut();
        startup_info_ex.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;

        // 7. Create process suspended inside the AppContainer.
        let mut proc_info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            CreateProcessW(
                std::ptr::null(),
                cmd_wide.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1, // inherit; only handles marked inheritable (the pipe) pass
                CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                env_block.as_mut_ptr().cast(),
                cwd_wide.as_mut_ptr(),
                &startup_info_ex.StartupInfo,
                &mut proc_info,
            )
        };
        // The attribute list is consumed by CreateProcessW; clean it up regardless.
        unsafe {
            DeleteProcThreadAttributeList(attr_list);
            LocalFree(attr_list as _);
        }

        if ok == 0 {
            let last = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            unsafe {
                CloseHandle(stdout_read);
                CloseHandle(stdout_write);
            }
            let _ = std::fs::remove_dir_all(&workspace);
            return Err(DocodeError::Safety(format!(
                "CreateProcessW (suspended, AppContainer) failed; no process was started. (GetLastError={last})"
            )));
        }

        // 8. Assign to job BEFORE resuming (kill-on-close containment).
        if let Err(e) = job.assign(proc_info.hProcess) {
            unsafe {
                TerminateProcess(proc_info.hProcess, 1);
                CloseHandle(proc_info.hThread);
                CloseHandle(proc_info.hProcess);
                CloseHandle(stdout_read);
                CloseHandle(stdout_write);
            }
            let _ = std::fs::remove_dir_all(&workspace);
            return Err(e);
        }

        // 9. Resume the suspended main thread.
        let resumed = unsafe { ResumeThread(proc_info.hThread) };
        if resumed == u32::MAX {
            unsafe {
                TerminateProcess(proc_info.hProcess, 1);
                CloseHandle(proc_info.hThread);
                CloseHandle(proc_info.hProcess);
                CloseHandle(stdout_read);
                CloseHandle(stdout_write);
            }
            let _ = std::fs::remove_dir_all(&workspace);
            return Err(DocodeError::Safety(
                "ResumeThread failed; process terminated before execution.".into(),
            ));
        }

        unsafe {
            CloseHandle(stdout_write);
        }
        Ok((
            proc_info.hProcess,
            proc_info.hThread,
            proc_info.dwProcessId,
            workspace,
            stdout_read,
        ))
    }

    /// Wait for a sandboxed process to complete, with timeout, capturing its
    /// output. Returns (exit_code, timed_out, merged stdout+stderr bytes with
    /// both ends kept, whether bytes were dropped in between). Every chunk is
    /// also streamed verbatim to `log` when one is supplied, so nothing is lost
    /// to the caps. On timeout the WHOLE process tree is terminated via the Job
    /// Object.
    pub fn wait_for_completion(
        process_handle: HANDLE,
        thread_handle: HANDLE,
        timeout_ms: u32,
        job: &JobObject,
        stdout_pipe: HANDLE,
        mut log: Option<std::fs::File>,
    ) -> Result<(u32, bool, Vec<u8>, bool)> {
        use std::io::Write;
        const WAIT_TIMEOUT: u32 = 0x0000_0102;
        // Drain the pipe on a helper thread while the child runs; a full
        // pipe would otherwise wedge the child.
        let stdout_addr = stdout_pipe as usize;
        let reader = std::thread::spawn(move || {
            let stdout_pipe = stdout_addr as HANDLE;
            let mut head = Vec::with_capacity(8_192);
            let mut tail = Vec::new();
            let mut total: u64 = 0;
            loop {
                let mut chunk = [0u8; 8_192];
                let mut read_bytes: u32 = 0;
                let ok = unsafe {
                    windows_sys::Win32::Storage::FileSystem::ReadFile(
                        stdout_pipe,
                        chunk.as_mut_ptr(),
                        chunk.len() as u32,
                        &mut read_bytes,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 || read_bytes == 0 {
                    break;
                }
                let n = read_bytes as usize;
                capture_chunk(&mut head, &mut tail, &mut total, &chunk[..n]);
                if let Some(file) = log.as_mut() {
                    let _ = file.write_all(&chunk[..n]);
                }
            }
            unsafe {
                CloseHandle(stdout_pipe);
            }
            assemble_capture(&head, &tail, total)
        });
        let result = unsafe { WaitForSingleObject(process_handle, timeout_ms) };
        let timed_out = result == WAIT_TIMEOUT;
        if timed_out {
            let killed = unsafe { TerminateJobObject(job.handle(), 1) };
            if killed == 0 {
                let _ = unsafe { TerminateProcess(process_handle, 1) };
            }
            let _ = unsafe { WaitForSingleObject(process_handle, 5000) };
        } else if result == 0 {
            // Normal exit: fall through to code read below.
        } else {
            // Unexpected wait failure: stop the tree fail-safe, then report.
            let _ = unsafe { TerminateJobObject(job.handle(), 1) };
            let _ = unsafe { WaitForSingleObject(process_handle, 5000) };
            unsafe {
                CloseHandle(thread_handle);
                CloseHandle(process_handle);
            }
            let _ = reader.join();
            return Err(DocodeError::Safety(format!(
                "WaitForSingleObject failed (result=0x{result:08x})."
            )));
        }
        let exit_code = if timed_out {
            1
        } else {
            let mut exit_code: u32 = 0;
            unsafe { GetExitCodeProcess(process_handle, &mut exit_code) };
            if exit_code == 0 { 0 } else { exit_code }
        };
        unsafe {
            CloseHandle(thread_handle);
            CloseHandle(process_handle);
        }
        let (captured, truncated) = reader.join().unwrap_or_default();
        Ok((exit_code, timed_out, captured, truncated))
    }

    #[cfg(test)]
    mod discovery_tests {
        use super::{child_directory_below, newest_directory};
        use std::path::{Path, PathBuf};

        #[test]
        fn picks_the_newest_dotted_version_and_ignores_names() {
            let dir = tempfile::tempdir().unwrap();
            for name in ["14.9.1", "14.44.35207", "Current", "14.40.0"] {
                std::fs::create_dir(dir.path().join(name)).unwrap();
            }
            assert_eq!(
                newest_directory(dir.path()),
                Some(dir.path().join("14.44.35207"))
            );
        }

        #[test]
        fn finds_the_msvc_toolset_root() {
            let link = Path::new(
                r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64",
            );
            assert_eq!(
                child_directory_below(link, "MSVC"),
                Some(PathBuf::from(
                    r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207"
                ))
            );
        }

        #[test]
        fn finds_the_windows_sdk_root_and_version() {
            let bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64");
            assert_eq!(
                child_directory_below(bin, "Windows Kits"),
                Some(PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10"))
            );
            assert_eq!(
                child_directory_below(bin, "bin")
                    .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned())),
                Some("10.0.26100.0".to_string())
            );
        }

        #[test]
        fn ignores_paths_without_the_marker() {
            assert_eq!(
                child_directory_below(Path::new(r"C:\Windows\system32"), "MSVC"),
                None
            );
        }
    }
}

#[cfg(windows)]
#[allow(unused_imports)]
pub use windows_impl::*;

use std::sync::atomic::{AtomicBool, Ordering};

/// Smooth default mode: commands run in the project with the allowlist
/// environment (no AppContainer). Off in the library default; enabled by the
/// CLI's default prompt/session entry or an explicit `--mode vibe`.
static WORKSPACE_EXEC: AtomicBool = AtomicBool::new(false);
/// `--sandbox` / `--mode strict`: force the OS containment driver and refuse
/// workspace-allowlisted execution.
static STRICT_MODE: AtomicBool = AtomicBool::new(false);

pub fn enable_workspace_exec() {
    if !STRICT_MODE.load(Ordering::SeqCst) {
        WORKSPACE_EXEC.store(true, Ordering::SeqCst);
    }
}

pub fn set_strict_mode(strict: bool) {
    STRICT_MODE.store(strict, Ordering::SeqCst);
    if strict {
        WORKSPACE_EXEC.store(false, Ordering::SeqCst);
    }
}

pub fn workspace_exec_enabled() -> bool {
    WORKSPACE_EXEC.load(Ordering::SeqCst) && !STRICT_MODE.load(Ordering::SeqCst)
}

pub fn strict_mode_enabled() -> bool {
    STRICT_MODE.load(Ordering::SeqCst)
}

/// A qualified sandbox has passed the adversarial acceptance matrix on a
/// disposable native runner. Qualification is evidence-driven: it is true only
/// when a complete, binary-bound record (status QUALIFIED, every applicable
/// case passed) is present next to the binary. No valid record exists in a
/// normal build, so this stays false and execution stays disabled — fail-closed.
pub fn is_qualified() -> bool {
    crate::qualification::is_qualified()
}

/// Per-process opt-in for `process.run` while the containment driver is not
/// qualified. Set only from an explicit CLI flag, never from config, so the
/// default stays fail-closed and every unvetted run is a deliberate choice.
static UNTESTED_EXEC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_untested_exec_allowed(allowed: bool) {
    UNTESTED_EXEC.store(allowed, std::sync::atomic::Ordering::SeqCst);
}

/// True when a command may run at all. Qualification is the strong path; the
/// opt-in path is containment that has not been adversarially vetted, and the
/// workspace-allowlisted driver runs in the project with a scrubbed
/// environment. Neither ever counts as sandbox-qualified evidence.
pub fn exec_enabled() -> bool {
    is_qualified() || UNTESTED_EXEC.load(Ordering::SeqCst) || workspace_exec_enabled()
}

/// Refuse commands whose arguments point at credential files (`.env`,
/// `.env.*`, `.envrc`, `secrets.*`, private keys). No shell expansion is done
/// by the drivers, so checking each argument catches direct references; a
/// deliberate obfuscation inside an interpreter script (`-c "open(chr(...))"`)
/// still needs the OS sandbox (`--sandbox` / `--mode strict`).
pub fn credential_argument(argv: &[String]) -> Option<&str> {
    argv.iter().map(String::as_str).find(|arg| {
        let lower = arg.to_lowercase();
        if lower.contains(".env") || lower.contains("secrets.") {
            return true;
        }
        lower
            .split(['/', '\\', ' ', '\t', '\'', '"', '=', ':', ';', ','])
            .any(|part| {
                part == "id_rsa"
                    || part == "id_ed25519"
                    || part == "id_ecdsa"
                    || part == "id_dsa"
                    || part.starts_with("id_rsa.")
                    || part.starts_with("id_ed25519.")
                    || part.ends_with(".pem")
                    || part.ends_with(".key")
                    || part.ends_with(".p12")
                    || part.ends_with(".pfx")
            })
    })
}

/// Run one command: workspace-allowlisted in the smooth default mode, the OS
/// containment driver under `--sandbox` / `--mode strict` (and the legacy
/// explicit-pipeline default when neither flag is set).
pub fn run_in_project(
    root: &std::path::Path,
    argv: &[String],
    timeout_ms: u32,
) -> crate::error::Result<CommandOutcome> {
    run_in_project_in(root, argv, timeout_ms, ".")
}

/// Validate and resolve a workspace-relative working directory: no absolute
/// path, drive, UNC, `..`, symlink or sensitive/private-state directory, and
/// the canonical result must stay inside the canonical workspace root.
fn resolve_working_dir(
    root: &std::path::Path,
    cwd: &str,
) -> crate::error::Result<std::path::PathBuf> {
    use crate::error::DocodeError;
    let canonical_root =
        std::fs::canonicalize(root).map_err(|e| crate::error::io_error(root, e))?;
    let trimmed = cwd.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(canonical_root);
    }
    if trimmed.contains('\0') {
        return Err(DocodeError::Safety("cwd contains a NUL byte.".into()));
    }
    if trimmed.contains(':')
        || trimmed.starts_with('\\')
        || trimmed.starts_with('/')
        || std::path::Path::new(trimmed).is_absolute()
    {
        return Err(DocodeError::Safety(
            "cwd must be a workspace-relative path; absolute, drive and UNC paths are refused."
                .into(),
        ));
    }
    let components: Vec<&str> = trimmed
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if components.contains(&"..") {
        return Err(DocodeError::Safety(
            "cwd may not contain '..' segments.".into(),
        ));
    }
    if components.is_empty() {
        return Ok(canonical_root);
    }
    let normalized = components.join("/");
    if crate::files::is_sensitive_path(&normalized) {
        return Err(DocodeError::Safety(
            "cwd may not be a credential or private-state directory.".into(),
        ));
    }
    let mut current = canonical_root.clone();
    for segment in &components {
        if crate::files::is_sensitive_path(segment) {
            return Err(DocodeError::Safety(
                "cwd may not be a credential or private-state directory.".into(),
            ));
        }
        current.push(segment);
        let meta =
            std::fs::symlink_metadata(&current).map_err(|e| crate::error::io_error(&current, e))?;
        if meta.file_type().is_symlink() {
            return Err(DocodeError::Safety(
                "cwd may not traverse a symlink.".into(),
            ));
        }
        if !meta.is_dir() {
            return Err(DocodeError::Safety(format!(
                "cwd '{normalized}' is not a directory."
            )));
        }
    }
    let canonical =
        std::fs::canonicalize(&current).map_err(|e| crate::error::io_error(&current, e))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(DocodeError::Safety(
            "cwd escapes the workspace root.".into(),
        ));
    }
    Ok(canonical)
}

/// Run one command with a validated workspace-relative working directory
/// (`cwd` is part of the invocation policy, not ignored).
pub fn run_in_project_in(
    root: &std::path::Path,
    argv: &[String],
    timeout_ms: u32,
    cwd: &str,
) -> crate::error::Result<CommandOutcome> {
    if let Some(token) = credential_argument(argv) {
        return Err(crate::error::DocodeError::Safety(format!(
            "command refused: arguments may not reference credential files (found '{}').",
            crate::redaction::safe_terminal(token)
        )));
    }
    let working_dir = resolve_working_dir(root, cwd)?;
    if workspace_exec_enabled() {
        run_captured_command(
            root,
            argv,
            timeout_ms,
            "WORKSPACE_ALLOWLISTED",
            "workspace-allowlisted",
            &working_dir,
        )
    } else {
        run_contained_in_project(root, argv, timeout_ms, &working_dir)
    }
}

/// The default driver: start the command in the project directory with a
/// scrubbed environment (only `ENV_ALLOWLIST` names, values that look like
/// credentials skipped), capture both streams head+tail, stream the full log,
/// and redact before returning. This is NOT an OS sandbox: there is no
/// filesystem or network jail (the child runs with the user's full privileges);
/// `--sandbox` / `--mode strict` selects the AppContainer / bwrap /
/// sandbox-exec drivers instead.
fn run_captured_command(
    root: &std::path::Path,
    argv: &[String],
    timeout_ms: u32,
    driver: &str,
    sandbox_label: &str,
    working_dir: &std::path::Path,
) -> crate::error::Result<CommandOutcome> {
    use crate::error::DocodeError;
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    if argv.is_empty() {
        return Err(DocodeError::Message(
            "process.run requires a non-empty argv".into(),
        ));
    }
    let home = crate::storage::ensure_project_home(root)?;
    let log_directory = home.join("tool-output");
    crate::storage::ensure_private_dir(&log_directory)?;
    let log_name = format!("process-{}.log", uuid::Uuid::new_v4());
    let log_path = log_directory.join(&log_name);
    let log_file = std::fs::File::create(&log_path).ok();
    let log_relative = log_file
        .as_ref()
        .map(|_| format!(".docode/tool-output/{log_name}"));
    let scratch = root.join(".docode").join("scratch");
    let _ = crate::storage::ensure_private_dir(&scratch);
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir(working_dir)
        .env_clear();
    for key in ENV_ALLOWLIST {
        if let Some(value) = std::env::var_os(key) {
            if value
                .to_str()
                .is_some_and(|text| crate::redaction::redact(text) != text)
            {
                continue;
            }
            command.env(key, value);
        }
    }
    command
        .env("TEMP", &scratch)
        .env("TMP", &scratch)
        .env("TMPDIR", &scratch)
        .env("DOCODE_WORKSPACE", root);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|error| DocodeError::Message(format!("could not start '{}': {error}", argv[0])))?;
    struct WorkspaceCapture {
        head: Vec<u8>,
        tail: Vec<u8>,
        total: u64,
    }
    let capture = Arc::new(Mutex::new(WorkspaceCapture {
        head: Vec::new(),
        tail: Vec::new(),
        total: 0,
    }));
    let log = Arc::new(Mutex::new(log_file));
    let spawn_reader = |stream: Box<dyn Read + Send>,
                        capture: Arc<Mutex<WorkspaceCapture>>,
                        log: Arc<Mutex<Option<std::fs::File>>>| {
        std::thread::spawn(move || {
            let mut reader = stream;
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let chunk = &buffer[..n];
                        let mut state = capture.lock().unwrap_or_else(|e| e.into_inner());
                        let state = &mut *state;
                        capture_chunk(&mut state.head, &mut state.tail, &mut state.total, chunk);
                        if let Some(file) = log.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                            let _ = file.write_all(chunk);
                        }
                    }
                }
            }
        })
    };
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DocodeError::Message("process stdout pipe unavailable".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| DocodeError::Message("process stderr pipe unavailable".into()))?;
    let out_thread = spawn_reader(Box::new(stdout), Arc::clone(&capture), Arc::clone(&log));
    let err_thread = spawn_reader(Box::new(stderr), Arc::clone(&capture), Arc::clone(&log));
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if started.elapsed() >= Duration::from_millis(u64::from(timeout_ms.max(1))) {
            let _ = child.kill();
            let _ = child.wait();
            timed_out = true;
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = out_thread.join();
    let _ = err_thread.join();
    let (bytes, truncated, total) = {
        let state = capture.lock().unwrap_or_else(|e| e.into_inner());
        let (bytes, truncated) = assemble_capture(&state.head, &state.tail, state.total);
        (bytes, truncated, state.total)
    };
    *log.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if log_relative.is_some()
        && let Ok(raw) = std::fs::read(&log_path)
    {
        let full = crate::redaction::redact(&String::from_utf8_lossy(&raw));
        let _ = std::fs::write(&log_path, full);
    }
    let exit_code = status.and_then(|s| s.code()).map(|c| c as u32).unwrap_or(1);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let redacted = crate::redaction::redact(&text);
    let output_sha256 = crate::storage::sha256(&bytes);
    let receipt = serde_json::json!({
        "tool": "process.run",
        "driver": driver,
        "argv": argv,
        "cwd": working_dir.display().to_string(),
        "exit_code": exit_code,
        "timed_out": timed_out,
        "output_sha256": output_sha256,
        "output_bytes": total,
        "output_captured_bytes": bytes.len(),
        "output_log": log_relative,
        "output_truncated": truncated,
        "patch_hash": serde_json::Value::Null,
        "sandbox": sandbox_label,
        "confinement": "env-allowlist-only",
        "filesystem_jail": false,
        "network_jail": false,
        "timestamp": crate::storage::timestamp(),
    })
    .to_string();
    let _ = crate::audit::append(
        root,
        "process.run",
        if exit_code == 0 && !timed_out {
            "succeeded"
        } else {
            "failed"
        },
        std::collections::BTreeMap::from([
            ("argv".into(), serde_json::json!(argv)),
            ("exitCode".into(), serde_json::json!(exit_code)),
            ("timedOut".into(), serde_json::json!(timed_out)),
            ("outputSha256".into(), serde_json::json!(output_sha256)),
            ("driver".into(), serde_json::json!(driver)),
            ("receipt".into(), serde_json::json!(receipt)),
        ]),
    );
    Ok(CommandOutcome {
        exit_code,
        timed_out,
        output: redacted,
        output_sha256,
        receipt,
        log: log_relative,
    })
}

/// Strict mode on Linux/macOS: wrap the command in `bwrap` (Linux) or
/// `sandbox-exec` (macOS) when present on PATH. Missing binaries fail closed;
/// the default workspace-allowlisted driver is used when strict is not passed.
#[cfg(not(windows))]
fn run_contained_in_project(
    root: &std::path::Path,
    argv: &[String],
    timeout_ms: u32,
    working_dir: &std::path::Path,
) -> crate::error::Result<CommandOutcome> {
    use crate::error::DocodeError;
    if argv.is_empty() {
        return Err(DocodeError::Message(
            "process.run requires a non-empty argv".into(),
        ));
    }
    let root_text = root.display().to_string();
    if cfg!(target_os = "linux") && crate::which_exe("bwrap").is_some() {
        let mut wrapped: Vec<String> = vec![
            "bwrap".into(),
            "--ro-bind".into(),
            "/".into(),
            "/".into(),
            "--dev".into(),
            "/dev".into(),
            "--proc".into(),
            "/proc".into(),
            "--bind".into(),
            root_text.clone(),
            root_text.clone(),
            "--chdir".into(),
            working_dir.display().to_string(),
            "--unshare-net".into(),
            "--die-with-parent".into(),
            "--".into(),
        ];
        wrapped.extend(argv.iter().cloned());
        return run_captured_command(root, &wrapped, timeout_ms, "BWRAP", "bwrap", working_dir);
    }
    if cfg!(target_os = "macos") && crate::which_exe("sandbox-exec").is_some() {
        let mut wrapped: Vec<String> = vec![
            "sandbox-exec".into(),
            "-p".into(),
            "(version 1)(allow default)(deny network*)".into(),
            "--".into(),
        ];
        wrapped.extend(argv.iter().cloned());
        return run_captured_command(
            root,
            &wrapped,
            timeout_ms,
            "SANDBOX_EXEC",
            "sandbox-exec",
            working_dir,
        );
    }
    Err(DocodeError::Safety(
        "strict mode: no OS sandbox binary found on this platform (need bwrap on Linux or macOS sandbox-exec); no command was run. Re-run without --sandbox / --mode strict to use the workspace-allowlisted driver.".into(),
    ))
}

pub fn status_text() -> String {
    if is_qualified() {
        "Sandbox: available (qualified)".to_string()
    } else if workspace_exec_enabled() {
        "Sandbox: workspace-allowlisted driver active (commands run in the project directory with the allowlisted environment; no AppContainer). Pass --sandbox or --mode strict for OS containment.".to_string()
    } else if cfg!(windows) {
        let record = if crate::qualification::record_present() {
            "a qualification record was found but is incomplete, binary-bound check failed, or not all applicable cases passed"
        } else {
            "no qualification record is present"
        };
        format!(
            "Sandbox: primitives implemented (AppContainer + Job Object + private workspace DACL + sanitized env + OS network deny), but NOT qualified — {record}. Agent tool execution (process.run) is off until qualification, except --allow-untested-sandbox, which lets the loop run only the declared [tests].command as LOCAL_UNSANDBOXED evidence. A human can still run one explicit command with `docode sandbox exec --approve -- <exe> [args...]`: the containment driver runs it, it is not qualified evidence, and no isolation claim is made. To unlock: let the sandbox matrix run on a disposable runner (.github/workflows/sandbox-matrix-windows.yml), download the docode-qualified-* artifact, and keep docode-qualification.json next to docode.exe."
        )
    } else {
        "Sandbox: strict OS containment uses the platform wrapper (Linux: bwrap; macOS: sandbox-exec, which denies network only), but the wrappers are NOT qualified and untested in this build. The default prompt/session mode uses the workspace-allowlisted driver: the command runs in the project directory with the allowlisted environment and is labelled LOCAL_UNSANDBOXED. Pass --sandbox / --mode strict to use the wrapper (it fails closed if the wrapper binary is missing)."
            .to_string()
    }
}

// Last item in the file on purpose: rustc rejects any item that follows a
// `#[cfg(test)]` module in a test build, and on non-Windows builds the items
// above it are cfg-stripped, which moved this module off the end.
#[cfg(test)]
mod capture_tests {
    use super::{
        CAPTURE_HEAD_BYTES, CAPTURE_TAIL_BYTES, assemble_capture, capture_chunk,
        credential_argument, executable_read_root,
    };
    use std::path::{Path, PathBuf};

    #[test]
    fn refuses_command_arguments_that_name_credential_files() {
        let argv = |parts: &[&str]| parts.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(credential_argument(&argv(&["cat", ".env"])).is_some());
        assert!(credential_argument(&argv(&["cat", ".env.local"])).is_some());
        assert!(credential_argument(&argv(&["sh", "-c", "cat .env.local"])).is_some());
        assert!(credential_argument(&argv(&["type", r"config\.env"])).is_some());
        assert!(credential_argument(&argv(&["cat", "secrets.toml"])).is_some());
        assert!(credential_argument(&argv(&["cat", "id_rsa"])).is_some());
        assert!(credential_argument(&argv(&["type", ".ENV"])).is_some());
        assert!(credential_argument(&argv(&["cat", "PRIVATE.KEY"])).is_some());
        assert!(credential_argument(&argv(&["cargo", "test", "--quiet"])).is_none());
        assert!(credential_argument(&argv(&["git", "status"])).is_none());
    }

    #[test]
    fn status_text_names_the_opt_in_instead_of_claiming_execution_is_disabled() {
        if cfg!(windows) && !super::is_qualified() {
            let text = super::status_text();
            assert!(!text.contains("Arbitrary command execution is disabled"));
            assert!(text.contains("--approve"));
        }
    }

    /// Stream `chunks` through the two-ended capture and report the capture
    /// plus the numbers it must be checked against.
    fn capture_ends(chunks: &[Vec<u8>]) -> (Vec<u8>, bool, usize, usize, usize) {
        let mut head = Vec::new();
        let mut tail = Vec::new();
        let mut total = 0u64;
        for chunk in chunks {
            capture_chunk(&mut head, &mut tail, &mut total, chunk);
        }
        let streamed: usize = chunks.iter().map(Vec::len).sum();
        assert_eq!(total as usize, streamed, "the byte count must be exact");
        let (captured, truncated) = assemble_capture(&head, &tail, total);
        (captured, truncated, streamed, head.len(), tail.len())
    }

    #[test]
    fn under_the_caps_the_capture_is_the_exact_bytes() {
        let first = b"FIRST_ROOT_CAUSE_123\n".to_vec();
        let last = b"LAST_VERDICT_456\n".to_vec();
        let (captured, truncated, streamed, head, tail) =
            capture_ends(&[first.clone(), last.clone()]);
        assert!(!truncated);
        assert_eq!(head, streamed, "under the caps the head holds it all");
        assert_eq!(tail, 0);
        assert_eq!(captured.len(), streamed);
        assert_eq!(&captured[..], [first, last].concat());
    }

    #[test]
    fn over_the_caps_keeps_head_and_marker_and_tail() {
        let first = b"FIRST_ROOT_CAUSE_123\n".to_vec();
        let last = b"LAST_VERDICT_456\n".to_vec();
        let filler = vec![b'x'; 8_192];
        let mut chunks = vec![first.clone()];
        let mut streamed = first.len();
        while streamed < 3_500_000 {
            chunks.push(filler.clone());
            streamed += filler.len();
        }
        chunks.push(last.clone());
        let (captured, truncated, total, head, tail) = capture_ends(&chunks);
        assert!(truncated, "3.5 MB cannot fit in head + tail");
        assert_eq!(head, CAPTURE_HEAD_BYTES);
        assert_eq!(tail, CAPTURE_TAIL_BYTES);
        assert!(captured.starts_with(&first), "the first error was dropped");
        assert!(captured.ends_with(&last), "the verdict was dropped");
        let marker = format!("\n[... {} bytes elided ...]\n", total - head - tail);
        assert!(
            captured
                .windows(marker.len())
                .any(|window| window == marker.as_bytes()),
            "missing the exact marker {marker:?}"
        );
        assert_eq!(
            captured.len(),
            head + tail + marker.len(),
            "head, marker and tail must be the whole capture"
        );
    }

    #[test]
    fn exactly_at_the_caps_has_no_marker_and_no_duplicate() {
        let payload: Vec<u8> = (0..CAPTURE_HEAD_BYTES + CAPTURE_TAIL_BYTES)
            .map(|i| b'a' + (i % 26) as u8)
            .collect();
        let chunks: Vec<Vec<u8>> = payload.chunks(7_919).map(|chunk| chunk.to_vec()).collect();
        let (captured, truncated, total, head, tail) = capture_ends(&chunks);
        assert!(!truncated);
        assert_eq!(head + tail, total);
        assert_eq!(captured, payload, "no marker and no duplicated bytes");
    }

    #[test]
    fn never_grants_the_user_profile_or_a_drive_root() {
        #[cfg(windows)]
        {
            assert_eq!(
                executable_read_root(Path::new(r"C:\python.exe")),
                None,
                "a drive root must never be granted"
            );
            if let Some(home) = std::env::var_os("USERPROFILE") {
                let exe = Path::new(&home).join("python.exe");
                assert_eq!(
                    executable_read_root(&exe),
                    None,
                    "the bare user profile must never be granted"
                );
            }
            assert_eq!(
                executable_read_root(Path::new(r"C:\Python312\python.exe")),
                Some(PathBuf::from(r"C:\Python312")),
                "the interpreter's own directory is the grant"
            );
        }
        #[cfg(unix)]
        {
            assert_eq!(
                executable_read_root(Path::new("/")),
                None,
                "a filesystem root must never be granted"
            );
            if let Some(home) = std::env::var_os("HOME") {
                let exe = Path::new(&home).join("python3");
                assert_eq!(
                    executable_read_root(&exe),
                    None,
                    "the bare home directory must never be granted"
                );
            }
            assert_eq!(
                executable_read_root(Path::new("/usr/bin/python3")),
                Some(PathBuf::from("/usr/bin")),
                "the interpreter's own directory is the grant"
            );
        }
    }

    #[test]
    fn run_in_project_in_accepts_only_workspace_relative_existing_directories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub/deep")).unwrap();
        std::fs::create_dir_all(dir.path().join(".docode")).unwrap();
        std::fs::write(dir.path().join("not_a_dir.txt"), "x").unwrap();
        let canonical = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(
            super::resolve_working_dir(dir.path(), ".").unwrap(),
            canonical
        );
        assert_eq!(
            super::resolve_working_dir(dir.path(), "sub/deep").unwrap(),
            canonical.join("sub").join("deep")
        );
        for bad in [
            "../outside",
            "sub/../../outside",
            "C:\\Windows",
            "\\\\server\\share",
            "/etc",
            ".docode",
            "not_a_dir.txt",
            "missing",
        ] {
            assert!(
                super::resolve_working_dir(dir.path(), bad).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn workspace_allowlisted_driver_labels_receipt_and_captures_both_streams() {
        let dir = tempfile::tempdir().unwrap();
        let argv: Vec<String> = if cfg!(windows) {
            ["cmd", "/c", "echo ALLOWLISTED_OK & echo ERR_LINE 1>&2"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        } else {
            ["sh", "-c", "echo ALLOWLISTED_OK; echo ERR_LINE 1>&2"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        let outcome = super::run_captured_command(
            dir.path(),
            &argv,
            10_000,
            "WORKSPACE_ALLOWLISTED",
            "workspace-allowlisted",
            dir.path(),
        )
        .unwrap();
        assert_eq!(outcome.exit_code, 0);
        assert!(
            outcome.output.contains("ALLOWLISTED_OK"),
            "{}",
            outcome.output
        );
        assert!(outcome.output.contains("ERR_LINE"), "{}", outcome.output);
        assert!(
            outcome.receipt.contains("WORKSPACE_ALLOWLISTED"),
            "{}",
            outcome.receipt
        );
        assert!(outcome.log.is_some());
        let receipt: serde_json::Value =
            serde_json::from_str(&outcome.receipt).expect("receipt must be JSON");
        assert_eq!(receipt["tool"], "process.run");
        assert_eq!(receipt["driver"], "WORKSPACE_ALLOWLISTED");
        assert_eq!(receipt["sandbox"], "workspace-allowlisted");
        assert_eq!(receipt["confinement"], "env-allowlist-only");
        assert_eq!(receipt["filesystem_jail"], false);
        assert_eq!(receipt["network_jail"], false);
        assert_eq!(receipt["exit_code"], 0);
        assert_eq!(receipt["output_sha256"], outcome.output_sha256.as_str());
        assert_eq!(receipt["cwd"], dir.path().display().to_string());
        assert!(receipt["argv"].is_array());
        assert!(receipt["timestamp"].is_string());
        assert!(receipt.get("patch_hash").is_some());
        let log = receipt["output_log"]
            .as_str()
            .expect("receipt must name the output log");
        assert!(log.starts_with(".docode/tool-output/"), "{log}");
    }

    #[test]
    fn run_in_project_refuses_credential_file_arguments_before_running() {
        let dir = tempfile::tempdir().unwrap();
        for token in [".env", "secrets.toml", "id_rsa"] {
            let argv = vec!["cat".to_string(), token.to_string()];
            let err = match super::run_in_project(dir.path(), &argv, 10_000) {
                Ok(_) => panic!("credential argument '{token}' must be refused before running"),
                Err(err) => err,
            };
            let text = err.to_string();
            assert!(
                text.starts_with("security policy blocked the operation: command refused:"),
                "{text}"
            );
            assert!(
                text.contains(&format!(
                    "arguments may not reference credential files (found '{token}')."
                )),
                "{text}"
            );
        }
        assert!(
            !dir.path().join(".docode").exists(),
            "a refused command must not write a receipt or output log"
        );
    }
}

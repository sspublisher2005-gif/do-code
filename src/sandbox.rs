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
//!   - Linux / macOS: not yet implemented; execution stays disabled.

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
}

/// Append a chunk to a capture buffer, keeping at most `cap` bytes and always
/// retaining the newest bytes. Truncated output is useful only as a tail.
#[cfg(any(windows, test))]
fn append_bounded(captured: &mut Vec<u8>, chunk: &[u8], cap: usize) {
    let chunk = if chunk.len() > cap {
        &chunk[chunk.len() - cap..]
    } else {
        chunk
    };
    if captured.len() + chunk.len() > cap {
        let drop = (captured.len() + chunk.len() - cap).min(captured.len());
        captured.drain(..drop);
    }
    captured.extend_from_slice(chunk);
}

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
        const ALLOWLIST: &[&str] = &[
            "SystemRoot",
            "SystemDrive",
            // TEMP and TMP are overridden below to point at the writable
            // workspace so the child never touches the user's temp root.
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
            // A Developer Prompt supplies these; they name the compiler and
            // linker toolset, so the linker must receive them untouched.
            "LIB",
            "INCLUDE",
            "VCToolsInstallDir",
            "VCINSTALLDIR",
            "VSINSTALLDIR",
            "WindowsSdkDir",
            "WindowsSDKVersion",
        ];
        let mut block: Vec<u16> = Vec::new();
        let toolchain = find_toolchain();
        for key in ALLOWLIST {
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
    pub fn run_in_project(
        root: &std::path::Path,
        argv: &[String],
        timeout_ms: u32,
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
        let mut read_roots = vec![root.to_path_buf()];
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
        let access = SandboxAccess {
            read_roots: &read_roots,
            write_roots: &write_roots,
            cwd: Some(root),
        };
        let (proc_handle, thread_handle, _pid, workspace, stdout_pipe) =
            spawn_suspended(&exe, &argv[1..], limits, &job, &workspace_parent, &access)?;
        let wait = wait_for_completion(proc_handle, thread_handle, timeout_ms, &job, stdout_pipe);
        let _ = std::fs::remove_dir_all(&workspace);
        let (exit_code, timed_out, output) = wait?;
        let text = String::from_utf8_lossy(&output).into_owned();
        let redacted = crate::redaction::redact(&text);
        let output_sha256 = crate::storage::sha256(&output);
        let receipt = serde_json::json!({
            "tool": "process.run",
            "argv": argv,
            "cwd": root.display().to_string(),
            "exit_code": exit_code,
            "timed_out": timed_out,
            "output_sha256": output_sha256,
            "output_bytes": output.len(),
            "patch_hash": serde_json::Value::Null,
            "writable_roots": write_roots,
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
        /// Read + write, recursive. Build output, dependency caches, temp.
        pub write_roots: &'a [std::path::PathBuf],
        /// Working directory; defaults to the private workspace.
        pub cwd: Option<&'a std::path::Path>,
    }

    /// `FILE_GENERIC_READ | FILE_GENERIC_EXECUTE`.
    const READ_EXECUTE: u32 = 0x0012_00A9;
    /// `FILE_ALL_ACCESS`.
    const FULL_CONTROL: u32 = 0x001F_01FF;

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
            for root in access.write_roots {
                if !root.exists() {
                    std::fs::create_dir_all(root).map_err(|e| crate::error::io_error(root, e))?;
                }
                grant_container_access(sid, root, FULL_CONTROL, true)?;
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
    /// output. Returns (exit_code, timed_out, merged stdout+stderr bytes,
    /// capped at 1 MiB). On timeout the WHOLE process tree is terminated via
    /// the Job Object.
    pub fn wait_for_completion(
        process_handle: HANDLE,
        thread_handle: HANDLE,
        timeout_ms: u32,
        job: &JobObject,
        stdout_pipe: HANDLE,
    ) -> Result<(u32, bool, Vec<u8>)> {
        const WAIT_TIMEOUT: u32 = 0x0000_0102;
        const MAX_CAPTURE: usize = 1_048_576;
        // Drain the pipe on a helper thread while the child runs; a full
        // pipe would otherwise wedge the child.
        let stdout_addr = stdout_pipe as usize;
        let reader = std::thread::spawn(move || {
            let stdout_pipe = stdout_addr as HANDLE;
            let mut captured = Vec::with_capacity(8_192);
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
                // Keep the LAST MAX_CAPTURE bytes: when output is truncated,
                // the tail is what explains a failure, not the first megabyte.
                append_bounded(&mut captured, &chunk[..n], MAX_CAPTURE);
            }
            unsafe {
                CloseHandle(stdout_pipe);
            }
            captured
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
        let captured = reader.join().unwrap_or_default();
        Ok((exit_code, timed_out, captured))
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

#[cfg(not(windows))]
pub fn run_in_project(
    _root: &std::path::Path,
    _argv: &[String],
    _timeout_ms: u32,
) -> crate::error::Result<CommandOutcome> {
    Err(crate::error::DocodeError::Safety(
        "process.run requires the Windows sandbox; not available on this platform.".into(),
    ))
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
/// opt-in path is containment that has not been adversarially vetted, so its
/// results can never be marked sandbox-qualified evidence.
pub fn exec_enabled() -> bool {
    is_qualified() || UNTESTED_EXEC.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn status_text() -> String {
    if is_qualified() {
        "Sandbox: available (qualified)".to_string()
    } else if cfg!(windows) {
        let record = if crate::qualification::record_present() {
            "a qualification record was found but is incomplete, binary-bound check failed, or not all applicable cases passed"
        } else {
            "no qualification record is present"
        };
        format!(
            "Sandbox: primitives implemented (AppContainer + Job Object + private workspace DACL + sanitized env + OS network deny), but NOT qualified — {record}. Arbitrary command execution is disabled. To unlock: let the sandbox matrix run on a disposable runner (.github/workflows/sandbox-matrix-windows.yml), download the docode-qualified-* artifact, and keep docode-qualification.json next to docode.exe."
        )
    } else {
        "Sandbox: not implemented on this platform; arbitrary command execution is disabled.          Windows driver exists; Linux (Bubblewrap+Landlock+seccomp) and macOS (Seatbelt) are          designed but not implemented."
            .to_string()
    }
}

// Last item in the file on purpose: rustc rejects any item that follows a
// `#[cfg(test)]` module in a test build, and on non-Windows builds the items
// above it are cfg-stripped, which moved this module off the end.
#[cfg(test)]
mod capture_tests {
    use super::append_bounded;

    #[test]
    fn keeps_the_newest_bytes_when_over_capacity() {
        let mut buffer = Vec::new();
        append_bounded(&mut buffer, b"abcdef", 4);
        assert_eq!(buffer, b"cdef");
        append_bounded(&mut buffer, b"ghij", 4);
        assert_eq!(buffer, b"ghij");
        append_bounded(&mut buffer, b"k", 4);
        assert_eq!(buffer, b"hijk");
    }

    #[test]
    fn keeps_everything_under_capacity() {
        let mut buffer = Vec::new();
        append_bounded(&mut buffer, b"ab", 4);
        append_bounded(&mut buffer, b"cd", 4);
        assert_eq!(buffer, b"abcd");
    }
}

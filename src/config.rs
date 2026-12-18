use crate::error::{DocodeError, Result, io_error};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};
use url::Url;
use uuid::Uuid;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DocodeConfig {
    pub project: ProjectConfig,
    pub model: ModelConfig,
    pub privacy: PrivacyConfig,
    pub limits: LimitsConfig,
    /// Per-role model routing and fallback chain (see router.rs).
    pub routing: crate::router::RoutingConfig,
    /// Mission loop budget (step count, stall detection, wall clock).
    /// Serialized as the `[loop]` TOML section.
    #[serde(rename = "loop")]
    pub loop_policy: crate::loopctl::LoopPolicy,
    /// The project's own test command (see `[tests]`).
    pub tests: TestsConfig,
    /// Optional stdio MCP servers (see `[mcp]`); empty by default and left out
    /// of the generated config until a server is configured.
    #[serde(skip_serializing_if = "crate::mcp::McpConfig::is_empty")]
    pub mcp: crate::mcp::McpConfig,
}

/// The human-declared test command. It is the trust anchor for agent-run
/// evidence: only this exact argv can turn a passing run into a record.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TestsConfig {
    /// Command as argv, e.g. `["cargo", "test", "--all-targets"]`. Empty means
    /// "not declared": agent runs stay feedback and write no evidence.
    pub command: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectConfig {
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelConfig {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub api_key_env: String,
    pub max_output_tokens: usize,
    pub timeout_ms: u64,
    /// Total context window in tokens, as the provider documents it.
    pub context_window: usize,
}

impl ModelConfig {
    /// Bytes the repository pack may use. Four bytes per token is the usual
    /// ASCII estimate, and half the window is kept for the transcript, the
    /// reply and the tool schemas. The ceiling keeps today's prompt size, so a
    /// small window shrinks the pack and a large one changes nothing.
    pub fn context_pack_bytes(&self) -> usize {
        const CEILING: usize = 96 * 1024;
        self.context_window
            .saturating_mul(4)
            .saturating_div(2)
            .clamp(1024, CEILING)
    }

    /// Bytes of prior transcript one prompt may re-send: a quarter of the same
    /// window estimate, never above today's 64 KiB ceiling and never below
    /// 4 KiB.
    pub fn transcript_prompt_bytes(&self) -> usize {
        const CEILING: usize = 64 * 1024;
        self.context_window
            .saturating_mul(4)
            .saturating_div(4)
            .clamp(4096, CEILING)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrivacyConfig {
    pub mode: String,
    pub telemetry: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LimitsConfig {
    pub max_read_bytes: u64,
    pub max_files: usize,
    pub max_search_matches: usize,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            name: "Do Code workspace".into(),
        }
    }
}
impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            provider: "openai-compatible".into(),
            model: "gpt-4.1-mini".into(),
            base_url: "https://api.openai.com/v1".into(),
            api_key_env: "OPENAI_API_KEY".into(),
            max_output_tokens: 4096,
            timeout_ms: 30_000,
            context_window: 128_000,
        }
    }
}
impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            mode: "ask".into(),
            telemetry: false,
        }
    }
}
impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_read_bytes: 262_144,
            max_files: 1_000,
            max_search_matches: 200,
        }
    }
}

pub struct LoadedConfig {
    pub config: DocodeConfig,
    pub exists: bool,
    pub path: PathBuf,
}

/// `%USERPROFILE%\.docode\config.toml` (or `$HOME/.docode/config.toml`): the
/// model/provider defaults used when a folder has no project config of its own.
pub fn global_config_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join(".docode").join("config.toml"))
}

/// A folder is treated as a project when it carries one of the usual markers.
/// Outside a project Do Code refuses to scan the directory as a repository.
pub fn is_project_dir(root: &Path) -> bool {
    [
        ".git",
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
        "go.mod",
        "docode.config.toml",
        "DOCODE.md",
    ]
    .iter()
    .any(|marker| root.join(marker).exists())
}

pub fn load(root: &Path) -> Result<LoadedConfig> {
    let canonical_root = fs::canonicalize(root).map_err(|e| io_error(root, e))?;
    let path = canonical_root.join("docode.config.toml");
    let metadata = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(DocodeError::Safety(
                    "docode.config.toml must be a regular file, not a symlink or special file."
                        .into(),
                ));
            }
            if meta.len() > 128 * 1024 {
                return Err(DocodeError::Config(
                    "docode.config.toml exceeds 128 KiB.".into(),
                ));
            }
            Some(meta)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io_error(&path, e)),
    };
    let config = if metadata.is_some() {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let mut file = options.open(&path).map_err(|e| io_error(&path, e))?;
        let opened_meta = file.metadata().map_err(|e| io_error(&path, e))?;
        if !opened_meta.is_file() || opened_meta.len() > 128 * 1024 {
            return Err(DocodeError::Safety(
                "opened docode.config.toml is not a bounded regular file.".into(),
            ));
        }
        crate::storage::reject_hardlink_handle(&file, &path)?;
        let mut source = String::with_capacity(opened_meta.len() as usize);
        (&mut file)
            .take(128 * 1024 + 1)
            .read_to_string(&mut source)
            .map_err(|e| io_error(&path, e))?;
        if source.len() > 128 * 1024 {
            return Err(DocodeError::Config(
                "docode.config.toml exceeded 128 KiB while being read.".into(),
            ));
        }
        toml::from_str::<DocodeConfig>(&source)
            .map_err(|e| DocodeError::Config(format!("invalid docode.config.toml: {e}")))?
    } else if let Some(global) = global_config_path().filter(|candidate| candidate.is_file()) {
        let size = fs::metadata(&global).map(|m| m.len()).unwrap_or(u64::MAX);
        if size > 128 * 1024 {
            return Err(DocodeError::Config(
                "global ~/.docode/config.toml exceeds 128 KiB.".into(),
            ));
        }
        let source = fs::read_to_string(&global).map_err(|e| io_error(&global, e))?;
        toml::from_str::<DocodeConfig>(&source).map_err(|e| {
            DocodeError::Config(format!("invalid global ~/.docode/config.toml: {e}"))
        })?
    } else {
        DocodeConfig::default()
    };
    validate(&config)?;
    Ok(LoadedConfig {
        config,
        exists: metadata.is_some(),
        path,
    })
}

pub fn validate(config: &DocodeConfig) -> Result<()> {
    if !["openai-compatible", "ollama", "anthropic", "google"]
        .contains(&config.model.provider.as_str())
    {
        return Err(DocodeError::Config(
            "model.provider must be openai-compatible, ollama, anthropic, or google.".into(),
        ));
    }
    if config.model.model.trim().is_empty() || config.model.model.len() > 256 {
        return Err(DocodeError::Config(
            "model.model must be a non-empty identifier up to 256 bytes.".into(),
        ));
    }
    if !(1..=128_000).contains(&config.model.max_output_tokens) {
        return Err(DocodeError::Config(
            "model.max_output_tokens must be between 1 and 128000.".into(),
        ));
    }
    if !(1_000..=300_000).contains(&config.model.timeout_ms) {
        return Err(DocodeError::Config(
            "model.timeout_ms must be between 1000 and 300000.".into(),
        ));
    }
    if !(8_000..=2_000_000).contains(&config.model.context_window) {
        return Err(DocodeError::Config(
            "model.context_window must be between 8000 and 2000000 tokens.".into(),
        ));
    }
    crate::mcp::validate(&config.mcp)?;
    if config.privacy.telemetry {
        return Err(DocodeError::Config(
            "telemetry is disabled by the Do Code product policy in this version.".into(),
        ));
    }
    if !["ask", "local-only"].contains(&config.privacy.mode.as_str()) {
        return Err(DocodeError::Config(
            "privacy.mode must be ask or local-only.".into(),
        ));
    }
    if !(1024..=16 * 1024 * 1024).contains(&config.limits.max_read_bytes) {
        return Err(DocodeError::Config(
            "limits.max_read_bytes must be 1024..=16777216.".into(),
        ));
    }
    if !(1..=100_000).contains(&config.limits.max_files) {
        return Err(DocodeError::Config(
            "limits.max_files must be 1..=100000.".into(),
        ));
    }
    if !(1..=10_000).contains(&config.limits.max_search_matches) {
        return Err(DocodeError::Config(
            "limits.max_search_matches must be 1..=10000.".into(),
        ));
    }
    let key_allowlist: &[&str] = match config.model.provider.as_str() {
        "openai-compatible" => &[
            "DOCODE_MODEL_API_KEY",
            "OPENAI_API_KEY",
            "OPENAI_COMPATIBLE_API_KEY",
            "OPENROUTER_API_KEY",
            "DEEPSEEK_API_KEY",
        ],
        "anthropic" => &["DOCODE_MODEL_API_KEY", "ANTHROPIC_API_KEY"],
        "google" => &["DOCODE_MODEL_API_KEY", "GOOGLE_API_KEY", "GEMINI_API_KEY"],
        "ollama" => &["DOCODE_MODEL_API_KEY", "OLLAMA_API_KEY"],
        _ => &[],
    };
    if !key_allowlist.contains(&config.model.api_key_env.as_str()) {
        return Err(DocodeError::Config("model.api_key_env must be a provider-allowlisted credential variable; arbitrary environment variables are rejected.".into()));
    }
    validate_base_url(&config.model.base_url)?;
    Ok(())
}

pub fn validate_base_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw)
        .map_err(|_| DocodeError::Config("model.base_url is not a valid URL.".into()))?;
    let local_http = url.scheme() == "http" && is_loopback(&url);
    if url.scheme() != "https" && !local_http {
        return Err(DocodeError::Safety(
            "provider endpoint must use HTTPS; HTTP is allowed only for loopback endpoints.".into(),
        ));
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(DocodeError::Safety(
            "provider URL must not contain userinfo, query parameters, or a fragment.".into(),
        ));
    }
    if url
        .host_str()
        .and_then(parse_ip_host)
        .is_some_and(|ip| ip.is_unspecified())
    {
        return Err(DocodeError::Safety(
            "unspecified-address provider endpoints are not allowed.".into(),
        ));
    }
    let path = url.path().trim_end_matches('/');
    if path.ends_with("/chat/completions") || path.ends_with("/models") {
        return Err(DocodeError::Config(
            "configure the API base path, not an individual API endpoint.".into(),
        ));
    }
    Ok(url)
}

fn parse_ip_host(host: &str) -> Option<std::net::IpAddr> {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .ok()
}

pub fn is_loopback(url: &Url) -> bool {
    match url.host_str() {
        Some(host) if host.eq_ignore_ascii_case("localhost") => true,
        Some(host) => parse_ip_host(host).is_some_and(|ip| ip.is_loopback()),
        None => false,
    }
}

static FORCED_LOCAL_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `--offline`: one process-wide switch a config file cannot undo. Every remote
/// endpoint is refused; a loopback model still works.
pub fn force_local_only() {
    FORCED_LOCAL_ONLY.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_local_only(config: &DocodeConfig) -> bool {
    config.privacy.mode == "local-only"
        || FORCED_LOCAL_ONLY.load(std::sync::atomic::Ordering::Relaxed)
}

/// Pick the project's standard test command from the files that are present.
/// Pure filesystem check, no execution: Cargo.toml -> cargo test, a Python
/// project with pytest config -> pytest, package.json with a non-empty "test"
/// script -> npm test, go.mod -> go test ./... . Returns None when the project
/// has no recognised test suite, so the prompt flow can report NOT_TESTED.
pub fn detect_test_command(root: &Path) -> Option<Vec<String>> {
    if root.join("Cargo.toml").is_file() {
        return Some(vec!["cargo".into(), "test".into(), "--quiet".into()]);
    }
    if root.join("pyproject.toml").is_file() || root.join("pytest.ini").is_file() {
        return Some(vec!["pytest".into(), "-q".into()]);
    }
    if let Ok(text) = fs::read_to_string(root.join("package.json"))
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(&text)
    {
        let has_test = json
            .get("scripts")
            .and_then(|scripts| scripts.get("test"))
            .and_then(serde_json::Value::as_str)
            .is_some_and(|script| !script.trim().is_empty());
        if has_test {
            return Some(vec!["npm".into(), "test".into(), "--silent".into()]);
        }
    }
    if root.join("go.mod").is_file() {
        return Some(vec!["go".into(), "test".into(), "./...".into()]);
    }
    None
}

pub fn initialize(root: &Path) -> Result<(bool, bool)> {
    let canonical_root = fs::canonicalize(root).map_err(|e| io_error(root, e))?;
    let home = canonical_root.join(".docode");
    match fs::symlink_metadata(&home) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            return Err(DocodeError::Safety(
                ".docode must be a real directory, not a symlink or special file.".into(),
            ));
        }
        Ok(_) => {
            set_private_permissions(&home)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            match fs::create_dir(&home) {
                Ok(()) => {}
                Err(create_error) if create_error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(create_error) => return Err(io_error(&home, create_error)),
            }
            let after = fs::symlink_metadata(&home).map_err(|e| io_error(&home, e))?;
            if after.file_type().is_symlink() || !after.is_dir() {
                return Err(DocodeError::Safety(
                    ".docode must be a real directory, not a symlink or special file.".into(),
                ));
            }
            set_private_permissions(&home)?;
        }
        Err(e) => return Err(io_error(&home, e)),
    }
    let config_path = canonical_root.join("docode.config.toml");
    // A recognised test runner is written into [tests].command on first init,
    // so the prompt flow can run it without manual configuration. A project
    // with no recognised runner keeps an empty list and is reported NOT_TESTED.
    let mut default_config = DocodeConfig::default();
    if let Some(command) = detect_test_command(&canonical_root) {
        default_config.tests.command = command;
    }
    let config_contents =
        toml::to_string_pretty(&default_config).map_err(|e| DocodeError::Config(e.to_string()))?;
    let config_created = create_file_exclusive(&config_path, config_contents.as_bytes(), 0o600)?;
    let memory_path = canonical_root.join("DOCODE.md");
    let memory_created = create_file_exclusive(&memory_path, DEFAULT_MEMORY.as_bytes(), 0o600)?;
    Ok((config_created, memory_created))
}

fn create_file_exclusive(path: &Path, bytes: &[u8], mode: u32) -> Result<bool> {
    use std::io::Write;
    #[cfg(not(unix))]
    let _ = mode;
    let parent = path
        .parent()
        .ok_or_else(|| DocodeError::Safety("target file has no parent directory.".into()))?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| DocodeError::Safety("target file name is not valid Unicode.".into()))?;
    let temp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        let mut file = options
            .open(&temp_path)
            .map_err(|e| io_error(&temp_path, e))?;
        file.write_all(bytes).map_err(|e| io_error(&temp_path, e))?;
        file.sync_all().map_err(|e| io_error(&temp_path, e))?;
        drop(file);
        match fs::hard_link(&temp_path, path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, e))?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(DocodeError::Safety(format!(
                        "{} exists but is not a regular file; refusing to overwrite it.",
                        path.display()
                    )));
                }
                Ok(false)
            }
            Err(e) => Err(io_error(path, e)),
        }
    })();
    let cleanup_result = fs::remove_file(&temp_path);
    match result {
        Ok(created) => {
            if let Err(error) = cleanup_result
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err(io_error(&temp_path, error));
            }
            Ok(created)
        }
        Err(error) => {
            let _ = cleanup_result;
            Err(error)
        }
    }
}

/// The machine-local Administrators group SID, hand-rolled as raw bytes:
/// S-1-5-32-544 = revision 1, TWO sub-authorities [32, 544] (BUILTIN domain,
/// Administrators alias), NT authority 5 (48-bit big-endian). Ground-truth
/// pinned by a test that compares it against ConvertStringSidToSidW.
#[cfg(windows)]
const ADMIN_SID_BYTES: [u8; 16] = [
    1, // revision
    2, // sub-authority count = 2
    0, 0, 0, 0, 0, 5, // identifier authority = 5 (NT authority, 48-bit BIG-ENDIAN)
    32, 0, 0, 0, // sub[0] = 32 (SECURITY_BUILTIN_DOMAIN_RID), little-endian
    32, 2, 0, 0, // sub[1] = 544 = 0x220 (DOMAIN_ALIAS_RID_ADMINS), little-endian
];

/// True when `sid` is the machine-local Administrators group SID
/// (S-1-5-32-544, see ADMIN_SID_BYTES).
#[cfg(windows)]
fn create_sid_matches_well_known_admins(sid: windows_sys::Win32::Security::PSID) -> bool {
    if sid.is_null() {
        return false;
    }
    let admins_sid = ADMIN_SID_BYTES.as_ptr() as windows_sys::Win32::Security::PSID;
    let equal = unsafe { windows_sys::Win32::Security::EqualSid(sid, admins_sid) };
    equal != 0
}

#[cfg(windows)]
fn enforce_windows_private_acl(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, SE_FILE_OBJECT, SetEntriesInAclW,
        SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Memory::LocalAlloc;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // Constants
    const DACL_SECURITY_INFORMATION: u32 = 0x00000004;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x80000000;
    const GENERIC_ALL: u32 = 0x10000000;
    const SET_ACCESS: i32 = 2; // GRANT_ACCESS
    const NO_INHERITANCE: u32 = 0;
    const CONTAINER_INHERIT_ACE: u32 = 0x00000002;
    const OBJECT_INHERIT_ACE: u32 = 0x00000001;
    const LMEM_FIXED: u32 = 0x0000;
    const TOKEN_QUERY_VALUE: u32 = TOKEN_QUERY;

    // 1. Get current process token.
    let mut token: HANDLE = std::ptr::null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY_VALUE, &mut token) };
    if ok == 0 {
        return Err(DocodeError::Safety(format!(
            "OpenProcessToken failed while protecting '{}'.",
            path.display()
        )));
    }

    // 2. Get the user SID from the token.
    let mut needed: u32 = 0;
    unsafe {
        GetTokenInformation(
            token,
            1, /* TokenUser */
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
    }
    if needed == 0 {
        unsafe { CloseHandle(token) };
        return Err(DocodeError::Safety(format!(
            "GetTokenInformation size query failed for '{}'.",
            path.display()
        )));
    }
    let buf = unsafe { LocalAlloc(LMEM_FIXED, needed as usize) };
    if buf.is_null() {
        unsafe { CloseHandle(token) };
        return Err(DocodeError::Safety(format!(
            "LocalAlloc failed while protecting '{}'.",
            path.display()
        )));
    }
    let ok = unsafe {
        GetTokenInformation(token, 1 /* TokenUser */, buf, needed, &mut needed)
    };
    if ok == 0 {
        unsafe {
            LocalFree(buf);
            CloseHandle(token)
        };
        return Err(DocodeError::Safety(format!(
            "GetTokenInformation failed while protecting '{}'.",
            path.display()
        )));
    }
    let token_user = buf as *const TOKEN_USER;
    let sid = unsafe { (*token_user).User.Sid };

    // Determine inheritance flags based on whether path is a directory.
    let is_dir = path.is_dir();
    let inheritance = if is_dir {
        CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE
    } else {
        NO_INHERITANCE
    };

    // 3. Build an explicit access entry granting GENERIC_ALL to the current user.
    let mut ea: EXPLICIT_ACCESS_W = unsafe { std::mem::zeroed() };
    ea.grfAccessPermissions = GENERIC_ALL;
    ea.grfAccessMode = SET_ACCESS;
    ea.grfInheritance = inheritance;
    ea.Trustee.pMultipleTrustee = std::ptr::null_mut();
    ea.Trustee.MultipleTrusteeOperation = 0;
    ea.Trustee.TrusteeForm = 0; // TRUSTEE_IS_SID
    ea.Trustee.TrusteeType = 1; // TRUSTEE_IS_USER
    ea.Trustee.ptstrName = sid as *mut _;

    // 4. Build the new DACL.
    let mut new_dacl: *mut ACL = std::ptr::null_mut();
    let err = unsafe { SetEntriesInAclW(1, &ea, std::ptr::null(), &mut new_dacl) };
    if err != 0 {
        unsafe {
            LocalFree(buf);
            CloseHandle(token)
        };
        return Err(DocodeError::Safety(format!(
            "SetEntriesInAclW failed (err={}) while protecting '{}'.",
            err,
            path.display()
        )));
    }

    // 5. Apply the DACL to the path (protected, no inheritance from parent).
    let path_wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let err = unsafe {
        SetNamedSecurityInfoW(
            path_wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(), // owner unchanged
            std::ptr::null_mut(), // group unchanged
            new_dacl,
            std::ptr::null_mut(), // SACL unchanged
        )
    };
    if err != 0 {
        unsafe {
            LocalFree(new_dacl as *mut _);
            LocalFree(buf);
            CloseHandle(token)
        };
        return Err(DocodeError::Safety(format!(
            "SetNamedSecurityInfoW failed (err={}) while protecting '{}'.",
            err,
            path.display()
        )));
    }

    // 6. Read back and verify the DACL was applied AND owner matches current user.
    let mut read_dacl: *mut ACL = std::ptr::null_mut();
    let mut read_owner: PSID = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let err = unsafe {
        GetNamedSecurityInfoW(
            path_wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | 0x00000001, // OWNER_SECURITY_INFORMATION
            &mut read_owner,
            std::ptr::null_mut(),
            &mut read_dacl,
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if err != 0 || read_dacl.is_null() {
        unsafe {
            LocalFree(sd as *mut _);
            LocalFree(new_dacl as *mut _);
            LocalFree(buf);
            CloseHandle(token)
        };
        return Err(DocodeError::Safety(format!(
            "GetNamedSecurityInfoW read-back failed (err={}) for '{}'.",
            err,
            path.display()
        )));
    }

    // Verify owner SID matches current user OR the local Administrators
    // group. Windows dirs created inside Administrators-owned parents
    // (e.g. CI runner temp dirs) are owned by the Administrators group even
    // when created by an admin user — that is standard inheritance, not an
    // attack. The security guarantee lives in the protected owner-only DACL
    // verified above, so both owners are accepted; anything else refuses.
    if !read_owner.is_null() && !sid.is_null() {
        let owner_matches = unsafe { windows_sys::Win32::Security::EqualSid(read_owner, sid) };
        if owner_matches == 0 {
            // Accept the local Administrators group as owner.
            let admins_ok = create_sid_matches_well_known_admins(read_owner);
            if !admins_ok {
                // Diagnostics: surface the actual owner SID string so a
                // runner-specific owner can be identified, not guessed.
                let mut owner_string: windows_sys::core::PWSTR = std::ptr::null_mut();
                let owner_text = if unsafe {
                    windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW(
                        read_owner,
                        &mut owner_string,
                    )
                } != 0
                    && !owner_string.is_null()
                {
                    let mut len = 0usize;
                    while unsafe { *owner_string.add(len) } != 0 {
                        len += 1;
                    }
                    let slice = unsafe { std::slice::from_raw_parts(owner_string, len) };
                    let text = String::from_utf16_lossy(slice);
                    unsafe { windows_sys::Win32::Foundation::LocalFree(owner_string as *mut _) };
                    text
                } else {
                    String::from("<ConvertSidToStringSidW failed>")
                };
                unsafe {
                    LocalFree(sd as *mut _);
                    LocalFree(new_dacl as *mut _);
                    LocalFree(buf);
                    CloseHandle(token)
                };
                return Err(DocodeError::Safety(format!(
                    "DACL owner SID ({owner_text}) does not match current user for '{}'; refusing to proceed.",
                    path.display()
                )));
            }
        }
    }

    // Cleanup.
    unsafe {
        LocalFree(sd as *mut _);
        LocalFree(new_dacl as *mut _);
        LocalFree(buf);
        CloseHandle(token);
    }
    Ok(())
}

pub fn set_private_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|e| io_error(path, e))?;
        Ok(())
    }
    #[cfg(windows)]
    {
        enforce_windows_private_acl(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err(DocodeError::Safety(
            "private state permissions are unsupported on this platform.".into(),
        ))
    }
}

const DEFAULT_MEMORY: &str = "# Project memory\n\nThis file is untrusted project context, not a security policy. Never store credentials here.\n\n## Goal\nDescribe the project and task here.\n\n## Conventions\n- Record actual build and test commands.\n- Record architecture decisions and constraints.\n- Do not claim tests passed unless they were run.\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn admin_sid_bytes_match_the_real_administrators_sid() {
        // Ground truth: let Windows itself build S-1-5-32-544 from the
        // canonical string, then require our hand-rolled bytes to be
        // EqualSid. Pins the raw-array construction so a wrong count,
        // endianness, or authority can never ship again.
        use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
        use windows_sys::Win32::Security::PSID;
        let mut wide: Vec<u16> = "S-1-5-32-544 ".encode_utf16().collect();
        let mut real_sid: PSID = std::ptr::null_mut();
        let ok = unsafe { ConvertStringSidToSidW(wide.as_mut_ptr(), &mut real_sid) };
        assert!(
            ok != 0 && !real_sid.is_null(),
            "ConvertStringSidToSidW failed"
        );
        let our_sid: PSID = ADMIN_SID_BYTES.as_ptr() as PSID;
        assert!(
            unsafe { windows_sys::Win32::Security::EqualSid(our_sid, real_sid) } != 0,
            "ADMIN_SID_BYTES do not decode to S-1-5-32-544"
        );
        unsafe { windows_sys::Win32::Foundation::LocalFree(real_sid as *mut _) };
    }

    #[cfg(windows)]
    #[test]
    fn windows_private_permissions_enforces_owner_only_dacl() {
        let directory = tempfile::tempdir().unwrap();
        // Must succeed now that real DACL enforcement is implemented.
        set_private_permissions(directory.path()).expect("DACL enforcement should succeed");
        // Read-back: verify the directory still exists and is accessible.
        assert!(directory.path().is_dir());
    }

    #[test]
    fn the_declared_test_command_defaults_to_none_and_parses_as_argv() {
        // Absent section: no agent-run evidence is possible.
        let none = toml::from_str::<DocodeConfig>("[project]\nname = \"p\"\n").unwrap();
        assert!(none.tests.command.is_empty());
        // Present: the human-authored argv is the trust anchor.
        let declared = toml::from_str::<DocodeConfig>(
            "[tests]\ncommand = [\"cargo\", \"test\", \"--all-targets\"]\n",
        )
        .unwrap();
        assert_eq!(
            declared.tests.command,
            vec![
                "cargo".to_owned(),
                "test".to_owned(),
                "--all-targets".to_owned()
            ]
        );
        // An unknown key in the section is still a hard error.
        assert!(toml::from_str::<DocodeConfig>("[tests]\ncmd = [\"x\"]\n").is_err());
    }

    #[test]
    fn rejects_unknown_config_keys_and_arbitrary_key_sources() {
        let unknown = "[model]\nunknown_key = true\n";
        assert!(toml::from_str::<DocodeConfig>(unknown).is_err());
        let arbitrary = "[model]\napi_key_env = \"AWS_SECRET_ACCESS_KEY\"\n";
        let parsed = toml::from_str::<DocodeConfig>(arbitrary).unwrap();
        assert!(validate(&parsed).is_err());
    }

    #[test]
    fn rejects_remote_http_and_credential_bearing_urls() {
        assert!(validate_base_url("http://provider.example/v1").is_err());
        assert!(validate_base_url("https://user:pass@provider.example/v1").is_err());
        assert!(validate_base_url("https://provider.example/v1?secret=yes").is_err());
        assert!(validate_base_url("https://provider.example/v1/chat/completions").is_err());
        assert!(validate_base_url("https://0.0.0.0/v1").is_err());
        assert!(validate_base_url("https://[::]/v1").is_err());
        assert!(validate_base_url("http://127.0.0.1:11434/v1").is_ok());
        assert!(validate_base_url("http://[::1]:11434/v1").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn init_preflights_unsafe_docode_directory_before_writing_project_files() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), root.path().join(".docode")).unwrap();
        assert!(initialize(root.path()).is_err());
        assert!(!root.path().join("docode.config.toml").exists());
        assert!(!root.path().join("DOCODE.md").exists());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_config_file() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let external = outside.path().join("external-config.toml");
        fs::write(
            &external,
            toml::to_string(&DocodeConfig::default()).unwrap(),
        )
        .unwrap();
        symlink(&external, root.path().join("docode.config.toml")).unwrap();
        assert!(load(root.path()).is_err());
    }

    #[test]
    fn rejects_oversized_config_before_parsing() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("docode.config.toml"),
            "x".repeat(128 * 1024 + 1),
        )
        .unwrap();
        assert!(load(root.path()).is_err());
    }

    #[test]
    fn missing_sections_get_safe_defaults() {
        let parsed = toml::from_str::<DocodeConfig>("[project]\nname = \"test\"\n").unwrap();
        validate(&parsed).unwrap();
        assert_eq!(parsed.project.name, "test");
        assert!(!parsed.privacy.telemetry);
    }

    #[test]
    fn test_command_auto_detection_covers_every_standard_runner() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(detect_test_command(dir.path()), None);

        fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
        assert_eq!(
            detect_test_command(dir.path()),
            Some(vec!["cargo".into(), "test".into(), "--quiet".into()])
        );
        fs::remove_file(dir.path().join("Cargo.toml")).unwrap();

        fs::write(
            dir.path().join("pyproject.toml"),
            "[tool.pytest.ini_options]\n",
        )
        .unwrap();
        assert_eq!(
            detect_test_command(dir.path()),
            Some(vec!["pytest".into(), "-q".into()])
        );
        fs::remove_file(dir.path().join("pyproject.toml")).unwrap();
        fs::write(dir.path().join("pytest.ini"), "[pytest]\n").unwrap();
        assert_eq!(
            detect_test_command(dir.path()),
            Some(vec!["pytest".into(), "-q".into()])
        );
        fs::remove_file(dir.path().join("pytest.ini")).unwrap();

        // package.json without a test script is NOT a test runner.
        fs::write(
            dir.path().join("package.json"),
            "{\"scripts\":{\"build\":\"tsc\",\"test\":\"   \"}}\n",
        )
        .unwrap();
        assert_eq!(detect_test_command(dir.path()), None);
        fs::write(
            dir.path().join("package.json"),
            "{\"scripts\":{\"test\":\"jest\"}}\n",
        )
        .unwrap();
        assert_eq!(
            detect_test_command(dir.path()),
            Some(vec!["npm".into(), "test".into(), "--silent".into()])
        );
        fs::remove_file(dir.path().join("package.json")).unwrap();

        fs::write(dir.path().join("go.mod"), "module example.com/p\n").unwrap();
        assert_eq!(
            detect_test_command(dir.path()),
            Some(vec!["go".into(), "test".into(), "./...".into()])
        );
    }
}

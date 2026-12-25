use crate::error::{DocodeError, Result, io_error};
use std::{
    collections::{BTreeSet, VecDeque},
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, serde::Serialize)]
pub struct FileEntry {
    pub path: String,
    pub kind: &'static str,
    pub size_bytes: u64,
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct SearchMatch {
    pub path: String,
    pub line: usize,
    pub text: String,
}

const BINARY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "ico", "pdf", "zip", "gz", "tgz", "7z", "exe", "dll",
    "so", "dylib", "class", "jar", "woff", "woff2", "ttf", "otf", "mp4", "mov", "mp3", "wav",
    "sqlite", "db",
];
const SKIP_DIRECTORIES: &[&str] = &[
    ".git",
    ".docode",
    "node_modules",
    "dist",
    "coverage",
    "vendor",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    "target",
    "build",
];
const MAX_SEARCH_QUERY: usize = 500;
const MAX_LINE_OUTPUT: usize = 500;
const MAX_SEARCH_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DIRECTORY_ENTRIES_SCANNED: usize = 100_000;

/// True when a path argument uses glob syntax (`*`, `?` or `[`). File tools
/// treat paths as literal and refuse these; only `workspace.list` expands them.
pub fn has_glob_metacharacters(requested: &str) -> bool {
    requested.contains('*') || requested.contains('?') || requested.contains('[')
}

fn glob_segment_matches(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((star_p, star_t)) = star {
            pi = star_p + 1;
            ti = star_t + 1;
            star = Some((star_p, ti));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn glob_matches(pattern: &str, path: &str) -> bool {
    fn segments(pattern: &[&str], path: &[&str]) -> bool {
        match pattern.first() {
            None => path.is_empty(),
            Some(&"**") => {
                if segments(&pattern[1..], path) {
                    return true;
                }
                !path.is_empty() && segments(pattern, &path[1..])
            }
            Some(segment) => {
                !path.is_empty()
                    && glob_segment_matches(segment, path[0])
                    && segments(&pattern[1..], &path[1..])
            }
        }
    }
    let p: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let t: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    segments(&p, &t)
}

/// Expand a workspace-relative glob (`*` and `?` per segment, `**` crosses
/// folders) deny-by-default: the scan uses `list`, which skips sensitive paths,
/// ignored directories and symlinks; every match is re-checked against the
/// sensitive-path floor, and matching is Unicode case-insensitive so `.ENV` or
/// mixed-case directory names cannot slip through. Absolute paths, drive
/// letters, UNC roots, `..`, `:` (ADS/drive) and character classes `[...]` are
/// refused rather than interpreted.
pub fn expand_glob(root: &Path, pattern: &str, max_matches: usize) -> Result<Vec<FileEntry>> {
    if !(1..=100_000).contains(&max_matches) {
        return Err(DocodeError::Safety(
            "glob match limit must be between 1 and 100000 entries.".into(),
        ));
    }
    if pattern.is_empty() || pattern.len() > 4_096 {
        return Err(DocodeError::Safety(
            "glob pattern must be 1..=4096 bytes.".into(),
        ));
    }
    if pattern.contains('\0') {
        return Err(DocodeError::Safety("path contains a NUL byte.".into()));
    }
    reject_alt_data_stream(pattern)?;
    if pattern.contains(':')
        || pattern.starts_with('\\')
        || pattern.starts_with('/')
        || Path::new(pattern).is_absolute()
    {
        return Err(DocodeError::Safety(
            "glob patterns must be workspace-relative; absolute, drive and UNC paths are refused."
                .into(),
        ));
    }
    let normalized = pattern.replace('\\', "/");
    let segments: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if segments.is_empty() {
        return Err(DocodeError::Safety(
            "glob pattern must name at least one path segment.".into(),
        ));
    }
    if segments.contains(&"..") {
        return Err(DocodeError::Safety(
            "glob patterns may not contain '..' segments.".into(),
        ));
    }
    if segments.iter().any(|part| part.contains(['[', ']'])) {
        return Err(DocodeError::Safety(
            "glob character classes [...] are not supported; use * and ? only.".into(),
        ));
    }
    let clean = segments.join("/");
    if !has_glob_metacharacters(&clean) {
        return list(root, &clean, true, max_matches);
    }
    let entries = list(root, ".", true, 100_000)?;
    let mut matched: Vec<FileEntry> = entries
        .into_iter()
        .filter(|entry| !is_sensitive_path(&entry.path) && glob_matches(&clean, &entry.path))
        .collect();
    matched.sort_by_key(|entry| entry.path.to_lowercase());
    matched.truncate(max_matches);
    Ok(matched)
}

pub fn list(
    root: &Path,
    requested: &str,
    recursive: bool,
    max_files: usize,
) -> Result<Vec<FileEntry>> {
    if !(1..=100_000).contains(&max_files) {
        return Err(DocodeError::Safety(
            "file listing limit must be between 1 and 100000 entries.".into(),
        ));
    }
    let root = fs::canonicalize(root).map_err(|e| io_error(root, e))?;
    let start = resolve_existing(&root, requested, Expected::Directory)?;
    let start_rel = relative_label(&root, &start);
    let mut queue = VecDeque::from([(start, start_rel)]);
    let mut output = Vec::new();
    // Directory-scoped .gitignore accumulation: each entry is the relative path
    // of the directory (as "/" path) and the rules that apply to it.
    let mut ignore_stack: Vec<(String, crate::gitignore::GitignoreSet)> = Vec::new();
    while let Some((directory, rel_directory)) = queue.pop_front() {
        // Load .gitignore rules for this directory before scanning it. Rules
        // from parent directories still apply; local rules are appended so the
        // last-matching-rule-wins behavior is preserved.
        let gitignore_path = directory.join(".gitignore");
        if let Ok(contents) = fs::read_to_string(&gitignore_path) {
            let mut local = crate::gitignore::GitignoreSet::default();
            local.parse(&contents);
            if !local.is_empty() {
                // Replace any previous rules for the same directory, append new.
                ignore_stack.retain(|(p, _)| p != &rel_directory);
                ignore_stack.push((rel_directory.clone(), local));
            }
        }
        let read_dir = match fs::read_dir(&directory) {
            Ok(items) => items,
            Err(_) => continue,
        };
        // Do not collect an arbitrarily large directory into memory. Retain only the
        // lexically earliest max_files names while scanning the whole directory.
        let mut selected = BTreeSet::<(String, OsString)>::new();
        let mut scanned_entries = 0_usize;
        for item in read_dir.filter_map(std::result::Result::ok) {
            scanned_entries += 1;
            if scanned_entries > MAX_DIRECTORY_ENTRIES_SCANNED {
                return Err(DocodeError::Safety(
                    "directory scan exceeded the 100000-entry limit; narrow the directory.".into(),
                ));
            }
            let name = item.file_name();
            let name_text = name.to_string_lossy();
            if should_skip_directory(&name_text) || is_sensitive_path(&name_text) {
                continue;
            }
            // Do not let symlinks/special files crowd out ordinary source files in the capped set.
            let file_type = match item.file_type() {
                Ok(kind) => kind,
                Err(_) => continue,
            };
            if file_type.is_symlink() || (!file_type.is_file() && !file_type.is_dir()) {
                continue;
            }
            let sort_key = name_text.to_lowercase();
            selected.insert((sort_key, name));
            if selected.len() > max_files {
                selected.pop_last();
            }
        }
        let names = selected
            .into_iter()
            .map(|(_, name)| name)
            .collect::<Vec<_>>();
        for name in names {
            let name_str = name.to_string_lossy().to_string();
            if should_skip_directory(&name_str) {
                continue;
            }
            let child_rel = if rel_directory == "." {
                name_str.clone()
            } else {
                format!("{rel_directory}/{name_str}")
            };
            if is_sensitive_path(&child_rel) {
                continue;
            }
            // Apply accumulated .gitignore rules (best-effort parity). The
            // sensitive-path floor above is never bypassed by ignore rules.
            let child_is_dir_candidate = {
                let child = match resolve_existing(&root, &child_rel, Expected::Any) {
                    Ok(path) => path,
                    Err(_) => continue,
                };
                let metadata = match fs::symlink_metadata(&child) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                metadata.is_dir()
            };
            let ignored = ignore_stack
                .iter()
                .any(|(_, rules)| rules.is_ignored(&child_rel, child_is_dir_candidate));
            if ignored {
                continue;
            }
            let child = match resolve_existing(&root, &child_rel, Expected::Any) {
                Ok(path) => path,
                Err(_) => continue,
            };
            let metadata = match fs::symlink_metadata(&child) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if metadata.is_dir() {
                output.push(FileEntry {
                    path: child_rel.clone(),
                    kind: "directory",
                    size_bytes: 0,
                });
                if recursive {
                    queue.push_back((child, child_rel));
                }
            } else if metadata.is_file() {
                output.push(FileEntry {
                    path: child_rel,
                    kind: "file",
                    size_bytes: metadata.len(),
                });
            }
            if output.len() >= max_files {
                return Ok(output);
            }
        }
    }
    Ok(output)
}

/// Resolve an existing, ordinary workspace file without following symlinks.
/// This is public so patch application can reuse exactly the same path policy as read-only tools.
pub fn resolve_workspace_file(root: &Path, requested: &str) -> Result<PathBuf> {
    let canonical_root = fs::canonicalize(root).map_err(|e| io_error(root, e))?;
    resolve_existing(&canonical_root, requested, Expected::File)
}

/// Resolve a not-yet-existing file path for creation. The parent directory
/// must exist as a real directory; the final component must be absent.
/// The same traversal/symlink/sensitive-path rules apply to every existing
/// component, so a create can never escape the workspace or touch private
/// state.
pub fn resolve_new_workspace_file(root: &Path, requested: &str) -> Result<PathBuf> {
    if requested.contains('\0') {
        return Err(DocodeError::Safety("path contains a NUL byte.".into()));
    }
    if has_glob_metacharacters(requested) {
        return Err(DocodeError::Safety(
            "glob patterns are only accepted by workspace.list; file paths are literal.".into(),
        ));
    }
    reject_alt_data_stream(requested)?;
    if Path::new(requested).is_absolute()
        || requested.starts_with('\\')
        || requested.as_bytes().get(1) == Some(&b':')
    {
        return Err(DocodeError::Safety(
            "absolute paths are not allowed; use a workspace-relative path.".into(),
        ));
    }
    let components = requested
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>();
    if components.contains(&"..") {
        return Err(DocodeError::Safety(
            "parent-directory traversal is not allowed.".into(),
        ));
    }
    let (name, parents) = components
        .split_last()
        .ok_or_else(|| DocodeError::Safety("a file path is required.".into()))?;
    if is_sensitive_path(requested) || is_sensitive_path(name) {
        return Err(DocodeError::Safety(
            "credential or private-state paths are denied.".into(),
        ));
    }
    let canonical_root = fs::canonicalize(root).map_err(|e| io_error(root, e))?;
    let mut current = canonical_root.clone();
    for segment in parents {
        if is_sensitive_path(segment) {
            return Err(DocodeError::Safety(
                "credential or private-state paths are denied.".into(),
            ));
        }
        current.push(segment);
        require_on_disk_name(&current, segment)?;
        let meta = fs::symlink_metadata(&current).map_err(|e| io_error(&current, e))?;
        if meta.file_type().is_symlink() {
            return Err(DocodeError::Safety(
                "symlink paths are not followed by Do Code.".into(),
            ));
        }
        if !meta.is_dir() {
            return Err(DocodeError::Safety(
                "a parent path component is not a directory.".into(),
            ));
        }
    }
    // Canonicalize the resolved parent and prove it is still inside the root.
    // The per-component `is_symlink` walk above is a filter, not a proof: a
    // directory reparse point that std does not report as a symlink would
    // otherwise let a create land outside the workspace. Reads already do this
    // check; creates must not be the weaker path.
    let parent = fs::canonicalize(&current).map_err(|e| io_error(&current, e))?;
    if !parent.starts_with(&canonical_root) {
        return Err(DocodeError::Safety(
            "resolved path escapes the workspace root.".into(),
        ));
    }
    let target = parent.join(name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(DocodeError::Safety(format!(
            "create refused: '{requested}' already exists."
        )));
    }
    Ok(target)
}

pub fn read(root: &Path, requested: &str, max_bytes: u64) -> Result<String> {
    let root = fs::canonicalize(root).map_err(|e| io_error(root, e))?;
    let path = resolve_existing(&root, requested, Expected::File)?;
    let metadata = fs::symlink_metadata(&path).map_err(|e| io_error(&path, e))?;
    if metadata.len() > max_bytes {
        return Err(DocodeError::Safety(format!(
            "file exceeds configured {max_bytes}-byte read limit."
        )));
    }
    if is_binary_extension(&path) {
        return Err(DocodeError::Safety(
            "binary files are not rendered by text file tools.".into(),
        ));
    }
    reject_hardlink(&metadata, &path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(&path).map_err(|e| io_error(&path, e))?;
    let after = file.metadata().map_err(|e| io_error(&path, e))?;
    if !after.is_file() || after.len() > max_bytes {
        return Err(DocodeError::Safety(
            "file changed during validation; refusing to read.".into(),
        ));
    }
    // Re-check the opened handle, not only the path metadata captured earlier.
    // The opened-handle check catches hard links on Unix and has a Win32 path; it does not prove all path-race defenses.
    reject_hardlink(&after, &path)?;
    crate::storage::reject_hardlink_handle(&file, &path)?;
    let mut bytes = Vec::with_capacity(after.len() as usize);
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| io_error(&path, e))?;
    if bytes.len() as u64 > max_bytes {
        return Err(DocodeError::Safety(
            "file exceeded the bounded read size.".into(),
        ));
    }
    if bytes.contains(&0) {
        return Err(DocodeError::Safety(
            "binary files are not rendered by text file tools.".into(),
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| DocodeError::Safety("file is not valid UTF-8 text.".into()))
}

pub fn search(
    root: &Path,
    query: &str,
    requested: &str,
    max_bytes: u64,
    max_files: usize,
    max_matches: usize,
) -> Result<Vec<SearchMatch>> {
    if query.is_empty() {
        return Err(DocodeError::Message(
            "search query must not be empty.".into(),
        ));
    }
    if query.len() > MAX_SEARCH_QUERY {
        return Err(DocodeError::Message(
            "search query exceeds 500 bytes.".into(),
        ));
    }
    if !(1..=10_000).contains(&max_matches) {
        return Err(DocodeError::Safety(
            "search match limit must be between 1 and 10000.".into(),
        ));
    }
    let entries = list(root, requested, true, max_files)?;
    let mut found = Vec::new();
    let mut total_bytes_scanned = 0_u64;
    for entry in entries.iter().filter(|e| {
        e.kind == "file"
            && !is_binary_extension(Path::new(&e.path))
            && !crate::outline::is_noise_path(&e.path)
    }) {
        let content = match read(root, &entry.path, max_bytes) {
            Ok(value) => value,
            Err(_) => continue,
        };
        total_bytes_scanned = total_bytes_scanned.saturating_add(content.len() as u64);
        if total_bytes_scanned > MAX_SEARCH_TOTAL_BYTES {
            return Err(DocodeError::Safety(
                "search exceeded the 16 MiB aggregate scan limit; narrow the directory or query."
                    .into(),
            ));
        }
        for (index, line) in content.lines().enumerate() {
            if line.contains(query) {
                found.push(SearchMatch {
                    path: entry.path.clone(),
                    line: index + 1,
                    text: safe_line(line, MAX_LINE_OUTPUT),
                });
                if found.len() >= max_matches {
                    return Ok(found);
                }
            }
        }
    }
    Ok(found)
}

/// Windows treats `name:stream` as an alternate data stream, which reads the
/// default file the sensitive-name floor just refused (`.env::$DATA`). Refuse
/// the syntax outright on Windows; ':' is a legal file-name byte elsewhere.
fn reject_alt_data_stream(requested: &str) -> Result<()> {
    if cfg!(windows) && requested.contains(':') {
        return Err(DocodeError::Safety(
            "':' is not allowed in a workspace path (drive syntax or alternate data stream)."
                .into(),
        ));
    }
    Ok(())
}

pub fn is_sensitive_path(requested: &str) -> bool {
    requested
        .split(['/', '\\'])
        .filter(|p| !p.is_empty())
        .any(|segment| {
            let lower = segment.to_lowercase();
            lower == ".env"
                || lower.starts_with(".env.")
                || lower.starts_with("secrets.")
                || matches!(
                    lower.as_str(),
                    ".envrc"
                        | ".docode"
                        | ".git"
                        | "node_modules"
                        | "target"
                        | "dist"
                        | "coverage"
                        | ".venv"
                        | "venv"
                        | ".ssh"
                        | ".aws"
                        | ".azure"
                        | ".gnupg"
                        | ".kube"
                        | ".npmrc"
                        | ".netrc"
                        | ".pypirc"
                        | "credentials"
                        | "credentials.json"
                        | "secrets"
                        | "secrets.json"
                        | "secrets.yaml"
                        | "secrets.yml"
                        | "id_rsa"
                        | "id_ed25519"
                        | "id_ecdsa"
                        | "id_dsa"
                        | "known_hosts"
                        | "cookies"
                        | "cookies.sqlite"
                        | "logins.json"
                        | "key4.db"
                )
                || lower.starts_with("id_rsa.")
                || lower.starts_with("id_ed25519.")
                || lower.contains("private-key")
                || lower.contains("private_key")
                || [
                    ".pem",
                    ".key",
                    ".p12",
                    ".pfx",
                    ".jks",
                    ".keystore",
                    ".mobileprovision",
                ]
                .iter()
                .any(|suffix| lower.ends_with(suffix))
        })
}

fn resolve_existing(root: &Path, requested: &str, expected: Expected) -> Result<PathBuf> {
    if requested.contains('\0') {
        return Err(DocodeError::Safety("path contains a NUL byte.".into()));
    }
    if has_glob_metacharacters(requested) {
        return Err(DocodeError::Safety(
            "glob patterns are only accepted by workspace.list; file paths are literal.".into(),
        ));
    }
    reject_alt_data_stream(requested)?;
    if Path::new(requested).is_absolute()
        || requested.starts_with('\\')
        || requested.as_bytes().get(1) == Some(&b':')
    {
        return Err(DocodeError::Safety(
            "absolute paths are not allowed; use a workspace-relative path.".into(),
        ));
    }
    let components = requested
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>();
    if components.contains(&"..") {
        return Err(DocodeError::Safety(
            "parent-directory traversal is not allowed.".into(),
        ));
    }
    if components.is_empty() {
        if matches!(expected, Expected::File) {
            return Err(DocodeError::Safety(
                "a regular workspace file path is required.".into(),
            ));
        }
        return Ok(root.to_path_buf());
    }
    let normalized = components.join("/");
    if is_sensitive_path(&normalized) {
        return Err(DocodeError::Safety(
            "credential or private-state paths are denied.".into(),
        ));
    }
    let mut current = root.to_path_buf();
    for (index, segment) in components.iter().enumerate() {
        if is_sensitive_path(segment) {
            return Err(DocodeError::Safety(
                "credential or private-state paths are denied.".into(),
            ));
        }
        current.push(segment);
        require_on_disk_name(&current, segment)?;
        let meta = fs::symlink_metadata(&current).map_err(|e| io_error(&current, e))?;
        if meta.file_type().is_symlink() {
            return Err(DocodeError::Safety(
                "symlink paths are not followed by Do Code.".into(),
            ));
        }
        if index + 1 < components.len() {
            if !meta.is_dir() {
                return Err(DocodeError::Safety(
                    "a parent path component is not a directory.".into(),
                ));
            }
            if should_skip_directory(segment) {
                return Err(DocodeError::Safety(
                    "private or generated directories are not readable by file tools.".into(),
                ));
            }
        }
    }
    let final_meta = fs::symlink_metadata(&current).map_err(|e| io_error(&current, e))?;
    if !(final_meta.is_file() || final_meta.is_dir()) {
        return Err(DocodeError::Safety("special files are denied.".into()));
    }
    match expected {
        Expected::File if !final_meta.is_file() => {
            return Err(DocodeError::Safety(
                "requested path is not a regular file.".into(),
            ));
        }
        Expected::Directory if !final_meta.is_dir() => {
            return Err(DocodeError::Safety(format!(
                "requested path '{normalized}' is a file, not a directory. Use workspace.read to read a single file."
            )));
        }
        _ => {}
    }
    reject_hardlink(&final_meta, &current)?;
    let canonical = fs::canonicalize(&current).map_err(|e| io_error(&current, e))?;
    if !canonical.starts_with(root) {
        return Err(DocodeError::Safety(
            "resolved path escapes the workspace root.".into(),
        ));
    }
    Ok(canonical)
}

#[derive(Clone, Copy)]
enum Expected {
    Any,
    File,
    Directory,
}
/// True when a component is spelled the way Windows may rewrite before it
/// touches the disk: an 8.3 short name (`DOCD~1`, `PROGRA~1`) or a trailing dot
/// or space. `file~`, the ordinary editor backup suffix, is not one of these.
fn could_be_an_alias(name: &str) -> bool {
    if name.ends_with('.') || name.ends_with(' ') {
        return true;
    }
    let bytes = name.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'~' && bytes[i + 1].is_ascii_digit() {
            let digits = bytes[i + 1..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let end = i + 1 + digits;
            if end == bytes.len() || bytes[end] == b'.' {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Refuse a component that aliases another on-disk name. The name checks above
/// see the spelling the caller sent, so on a volume where 8.3 names exist
/// `DOCD~1\config.json` opens `.docode\config.json` while no check recognises
/// it. A directory listing reports names as stored (the 8.3 alias is a separate
/// field, never the file name), so require an entry spelled this way; a literal
/// `notes~1.txt` has one and stays readable, an alias has none and is refused.
fn require_on_disk_name(current: &Path, segment: &str) -> Result<()> {
    if !could_be_an_alias(segment) {
        return Ok(());
    }
    let parent = current.parent().unwrap_or(Path::new("."));
    let spelled_as_on_disk = fs::read_dir(parent)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(segment))
            })
        })
        .unwrap_or(false);
    if !spelled_as_on_disk {
        return Err(DocodeError::Safety(format!(
            "{segment:?} is a Windows short-name alias and is not accepted; use the full name."
        )));
    }
    Ok(())
}

fn should_skip_directory(name: &str) -> bool {
    SKIP_DIRECTORIES
        .iter()
        .any(|skip| name.eq_ignore_ascii_case(skip))
}
fn is_binary_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| BINARY_EXTENSIONS.iter().any(|b| e.eq_ignore_ascii_case(b)))
        .unwrap_or(false)
}
fn relative_label(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .ok()
        .and_then(|p| p.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(".")
        .replace('\\', "/")
}
fn safe_line(value: &str, max: usize) -> String {
    let cleaned = crate::redaction::safe_terminal(&crate::redaction::redact(value));
    if cleaned.len() <= max {
        cleaned
    } else {
        format!(
            "{}…",
            &cleaned[..floor_char_boundary(&cleaned, max.saturating_sub(3))]
        )
    }
}
fn floor_char_boundary(value: &str, mut index: usize) -> usize {
    while !value.is_char_boundary(index) {
        index = index.saturating_sub(1);
    }
    index
}
fn reject_hardlink(meta: &fs::Metadata, path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() > 1 {
            return Err(DocodeError::Safety(format!(
                "hard-linked files are denied: {}",
                path.display()
            )));
        }
    }
    // Windows opened-handle hard-link enforcement is handled by storage::reject_hardlink_handle
    // after a file is opened. Path metadata alone is intentionally not treated as enough.
    #[cfg(windows)]
    {
        let _ = (meta, path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use tempfile::tempdir;
    #[test]
    fn list_respects_nested_gitignore_rules() {
        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("src")).unwrap();
        fs::create_dir_all(temp.path().join("src/generated")).unwrap();
        fs::write(temp.path().join("src/generated/out.rs"), "// generated\n").unwrap();
        fs::write(temp.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(temp.path().join(".gitignore"), "generated/\n").unwrap();
        fs::write(temp.path().join("debug.log"), "x\n").unwrap();
        fs::write(temp.path().join(".gitignore2"), "*.log\n").unwrap();
        // Top-level .gitignore ignores the generated/ directory.
        let entries = list(temp.path(), ".", true, 100).unwrap();
        assert!(!entries.iter().any(|e| e.path.contains("generated")));
        assert!(entries.iter().any(|e| e.path == "src/main.rs"));
        assert!(entries.iter().any(|e| e.path == "src"));
        // Debug.log is NOT ignored at top level (no *.log rule at top level).
        assert!(entries.iter().any(|e| e.path == "debug.log"));
    }

    #[test]
    fn list_respects_nested_gitignore_in_subdirectory() {
        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("pkg/cache")).unwrap();
        fs::write(temp.path().join("pkg/cache/data.tmp"), "x\n").unwrap();
        fs::write(temp.path().join("pkg/cache/keep.rs"), "fn keep() {}\n").unwrap();
        fs::write(temp.path().join("pkg/.gitignore"), "cache/\n*.tmp\n").unwrap();
        fs::write(temp.path().join("top.txt"), "ok\n").unwrap();
        let entries = list(temp.path(), ".", true, 100).unwrap();
        assert!(!entries.iter().any(|e| e.path.contains("cache")));
        assert!(!entries.iter().any(|e| e.path.ends_with(".tmp")));
        assert!(entries.iter().any(|e| e.path == "top.txt"));
    }

    #[test]
    fn denies_traversal_and_sensitive_paths() {
        assert!(resolve_existing(Path::new("/tmp"), "../etc/passwd", Expected::File).is_err());
        assert!(resolve_existing(Path::new("/tmp"), ".env", Expected::File).is_err());
        assert!(
            resolve_existing(Path::new("/tmp"), ".docode/audit.jsonl", Expected::File).is_err()
        );
        assert!(is_sensitive_path("private.pem"));
        assert!(is_sensitive_path("certs/client.p12"));
        assert!(is_sensitive_path("certs/client.pfx"));
        assert!(is_sensitive_path("certs/private.key"));
        assert!(is_sensitive_path("app/mobile.mobileprovision"));
        assert!(is_sensitive_path(".envrc"));
        assert!(is_sensitive_path(".ENV"));
        assert!(is_sensitive_path("config/.Env.Production"));
        assert!(is_sensitive_path("Secrets.TOML"));
        assert!(is_sensitive_path("certs/CLIENT.PEM"));
        assert!(!is_sensitive_path("src/env_helpers.rs"));
    }
    #[test]
    fn list_read_search_work_and_hide_env_files() {
        let temp = tempdir().unwrap();
        fs::create_dir(temp.path().join("src")).unwrap();
        fs::write(temp.path().join("src/main.rs"), "fn main() {}\n// needle\n").unwrap();
        fs::write(temp.path().join(".env"), "SECRET=do-not-read").unwrap();
        assert!(read(temp.path(), ".env", 4096).is_err());
        assert!(
            read(temp.path(), "src/main.rs", 4096)
                .unwrap()
                .contains("fn main")
        );
        assert!(
            list(temp.path(), ".", true, 100)
                .unwrap()
                .iter()
                .all(|e| !e.path.contains(".env"))
        );
        assert_eq!(
            search(temp.path(), "needle", ".", 4096, 100, 10)
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn search_previews_redact_credentials_before_terminal_display() {
        let temp = tempdir().unwrap();
        fs::write(
            temp.path().join("notes.txt"),
            "api_key=search-secret-value-123\n",
        )
        .unwrap();
        let found = search(temp.path(), "api_key", ".", 4096, 100, 10).unwrap();
        assert_eq!(found.len(), 1);
        assert!(!found[0].text.contains("search-secret-value-123"));
        assert!(found[0].text.contains("[REDACTED]"));
    }

    #[test]
    fn rejects_oversized_non_utf8_and_nul_containing_text_reads() {
        let workspace = tempdir().unwrap();
        fs::write(workspace.path().join("large.txt"), "12345").unwrap();
        fs::write(workspace.path().join("invalid.txt"), [0xff, 0xfe]).unwrap();
        fs::write(workspace.path().join("nul.txt"), b"before\0after").unwrap();
        assert!(read(workspace.path(), "large.txt", 4).is_err());
        assert!(read(workspace.path(), "invalid.txt", 4096).is_err());
        assert!(read(workspace.path(), "nul.txt", 4096).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_workspace_file() {
        use std::os::unix::fs::symlink;
        let workspace = tempdir().unwrap();
        let outside = tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), "outside-secret").unwrap();
        symlink(
            outside.path().join("secret.txt"),
            workspace.path().join("alias.txt"),
        )
        .unwrap();
        assert!(read(workspace.path(), "alias.txt", 4096).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_hardlinked_workspace_files() {
        let workspace = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let external = outside.path().join("secret.txt");
        fs::write(&external, "external-secret-value").unwrap();
        fs::hard_link(&external, workspace.path().join("alias.txt")).unwrap();
        assert!(read(workspace.path(), "alias.txt", 4096).is_err());
        assert_eq!(
            fs::read_to_string(&external).unwrap(),
            "external-secret-value"
        );
    }

    #[test]
    fn rejects_zero_limits_instead_of_returning_misleading_empty_results() {
        let temp = tempdir().unwrap();
        assert!(list(temp.path(), ".", true, 0).is_err());
        assert!(search(temp.path(), "x", ".", 4096, 10, 0).is_err());
    }
    #[test]
    fn list_is_case_insensitive_sorted_and_bounded() {
        let temp = tempdir().unwrap();
        for name in ["z.rs", "B.rs", "a.rs", "C.rs"] {
            fs::write(temp.path().join(name), "ok").unwrap();
        }
        let found = list(temp.path(), ".", false, 2).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, "a.rs");
        assert_eq!(found[1].path, "B.rs");
    }
    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlink_outside_workspace() {
        let temp = tempdir().unwrap();
        let outside = tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), "outside").unwrap();
        symlink(
            outside.path().join("secret.txt"),
            temp.path().join("escape.txt"),
        )
        .unwrap();
        assert!(read(temp.path(), "escape.txt", 4096).is_err());
    }

    #[test]
    fn glob_expansion_is_deny_by_default_and_case_insensitive() {
        let temp = tempdir().unwrap();
        fs::create_dir_all(temp.path().join("src/Nested")).unwrap();
        fs::create_dir_all(temp.path().join("tests")).unwrap();
        fs::create_dir_all(temp.path().join("target")).unwrap();
        fs::create_dir_all(temp.path().join(".docode")).unwrap();
        for (path, body) in [
            ("src/main.rs", "fn main() {}"),
            ("src/lib.rs", "pub fn lib() {}"),
            ("tests/a.rs", "#[test] fn a() {}"),
            ("src/Nested/B.RS", "fn nested() {}"),
            ("notes.TXT", "note"),
            ("target/gen.rs", "fn generated() {}"),
            (".docode/private.json", "{}"),
            (".env", "SECRET=1"),
            (".env.local", "SECRET=2"),
            ("secrets.json", "{}"),
            ("tests/.env.test", "SECRET=3"),
        ] {
            fs::write(temp.path().join(path), body).unwrap();
        }
        let paths = |pattern: &str| -> Vec<String> {
            expand_glob(temp.path(), pattern, 100)
                .unwrap()
                .into_iter()
                .map(|entry| entry.path)
                .collect()
        };
        let all_rs = paths("**/*.rs");
        for expected in ["src/main.rs", "src/lib.rs", "tests/a.rs", "src/Nested/B.RS"] {
            assert!(
                all_rs.contains(&expected.to_owned()),
                "missing {expected}: {all_rs:?}"
            );
        }
        assert!(
            !all_rs.iter().any(|p| p.starts_with("target/")),
            "{all_rs:?}"
        );
        let top_src = paths("src/*.rs");
        assert_eq!(
            top_src,
            vec!["src/lib.rs".to_owned(), "src/main.rs".to_owned()]
        );
        let deep = paths("src/**/*.RS");
        assert!(deep.contains(&"src/Nested/B.RS".to_owned()), "{deep:?}");
        assert!(deep.contains(&"src/main.rs".to_owned()), "{deep:?}");
        for hidden in [
            "**/*.ENV*",
            "**/.env*",
            ".docode/*",
            "secrets.*",
            "**/secrets.json",
            "tests/.ENV*",
        ] {
            assert!(paths(hidden).is_empty(), "{hidden} must match nothing");
        }
        // Literal file tools refuse glob syntax; only workspace.list expands it.
        assert!(read(temp.path(), "src/*.rs", 4096).is_err());
        assert!(resolve_workspace_file(temp.path(), "src/*.rs").is_err());
        assert!(resolve_new_workspace_file(temp.path(), "src/new?.rs").is_err());
        for bad in [
            "../*.rs",
            "src/../*.rs",
            "C:/Windows/*.rs",
            "\\\\server\\share\\*",
            "/etc/*",
            "[ab]*.rs",
        ] {
            assert!(
                expand_glob(temp.path(), bad, 10).is_err(),
                "{bad} must be refused"
            );
        }
        assert!(has_glob_metacharacters("**/*.rs"));
        assert!(!has_glob_metacharacters("src/main.rs"));
    }
}

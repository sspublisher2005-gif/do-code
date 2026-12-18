//! Compact, brace-aware repository outline.
//!
//! Produces one line per top-level symbol (functions, types, traits, impls)
//! with its file and line number, so a model can navigate a repo without
//! reading every file. No parser dependency: a small regex per language plus
//! a brace counter gives the symbol's span. Ranges are reported as
//! `file:line` only; the body is never included.

use crate::error::Result;
use std::fs;
use std::path::{Path, PathBuf};

const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".docode",
    "dist",
    "build",
    "__pycache__",
];

const SOURCE_EXTS: &[&str] = &[
    "rs", "py", "ts", "tsx", "js", "jsx", "go", "java", "c", "cpp", "h", "hpp",
];

/// Lockfiles and minified bundles are noise for outlines, search and the
/// context index. They are skipped unless a caller asks for the exact path
/// (reading a lockfile by name still works).
pub fn is_noise_path(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    let name = normalized.rsplit('/').next().unwrap_or(&normalized);
    name == "package-lock.json"
        || name.ends_with(".lock")
        || name.ends_with(".min.js")
        || name.ends_with(".min.css")
}

/// 1-based inclusive line span of a named symbol, or None when not found.
pub fn symbol_span(content: &str, ext: &str, name: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = content.lines().collect();
    let (line_no, _, _) = symbols(content, ext)
        .into_iter()
        .find(|(_, _, symbol)| symbol == name)?;
    let start = line_no;
    if ext == "py" {
        let base_indent = lines[start - 1]
            .chars()
            .take_while(|c| c.is_whitespace())
            .count();
        let mut end = start;
        for (i, line) in lines.iter().enumerate().skip(start) {
            if line.trim().is_empty() {
                continue;
            }
            let indent = line.chars().take_while(|c| c.is_whitespace()).count();
            if indent <= base_indent {
                break;
            }
            end = i + 1;
        }
        return Some((start, end));
    }
    let mut depth = 0i32;
    let mut seen = false;
    for (i, line) in lines.iter().enumerate().skip(start - 1) {
        for ch in line.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    seen = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        if seen && depth <= 0 {
            return Some((start, i + 1));
        }
        if !seen && i > start + 3 {
            break;
        }
    }
    if seen {
        Some((start, lines.len()))
    } else {
        Some((start, start))
    }
}

pub fn outline(root: &Path, max_lines: usize) -> Result<String> {
    let mut files: Vec<PathBuf> = Vec::new();
    collect_files(root, root, &mut files)?;
    files.sort();

    let mut out = String::new();
    let mut count = 0usize;
    for file in &files {
        if count >= max_lines {
            break;
        }
        let rel = file.strip_prefix(root).unwrap_or(file);
        let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Ok(content) = fs::read_to_string(file) else {
            continue;
        };
        for (line_no, kind, name) in symbols(&content, ext) {
            if count >= max_lines {
                break;
            }
            out.push_str(&format!(
                "{}:{} {} {}\n",
                rel.display(),
                line_no,
                kind,
                name
            ));
            count += 1;
        }
    }
    if count == 0 {
        out.push_str("(no symbols found)\n");
    }
    Ok(out)
}

fn collect_files(_root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if SKIP_DIRS.contains(&name.as_ref()) {
                continue;
            }
            collect_files(_root, &path, out)?;
        } else if path.is_file()
            && !is_noise_path(&path.to_string_lossy())
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
            && SOURCE_EXTS.contains(&ext)
        {
            out.push(path);
        }
    }
    Ok(())
}

fn symbols(content: &str, ext: &str) -> Vec<(usize, &'static str, String)> {
    let mut result = Vec::new();
    let lines: Vec<&str> = content.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
            continue;
        }
        // Rust
        if ext == "rs" {
            for (kw, kind) in [
                ("pub fn ", "fn"),
                ("fn ", "fn"),
                ("pub struct ", "struct"),
                ("struct ", "struct"),
                ("pub enum ", "enum"),
                ("enum ", "enum"),
                ("pub trait ", "trait"),
                ("trait ", "trait"),
                ("impl ", "impl"),
                ("pub type ", "type"),
                ("pub const ", "const"),
                ("pub static ", "static"),
            ] {
                if let Some(rest) = trimmed.strip_prefix(kw) {
                    let name = rest
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                        .unwrap_or("")
                        .to_string();
                    if !name.is_empty() {
                        result.push((i + 1, kind, name));
                    }
                    break;
                }
            }
        } else if ext == "py" {
            if let Some(rest) = trimmed.strip_prefix("def ") {
                let name = rest.split('(').next().unwrap_or("").trim().to_string();
                if !name.is_empty() {
                    result.push((i + 1, "fn", name));
                }
            } else if let Some(rest) = trimmed.strip_prefix("class ") {
                let name = rest
                    .split(['(', ':'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    result.push((i + 1, "class", name));
                }
            } else if let Some(rest) = trimmed.strip_prefix("async def ") {
                let name = rest.split('(').next().unwrap_or("").trim().to_string();
                if !name.is_empty() {
                    result.push((i + 1, "fn", name));
                }
            }
        } else if ext == "go" {
            if let Some(rest) = trimmed.strip_prefix("func ") {
                let name = rest
                    .trim_start_matches('(')
                    .split(['(', ' ', ')'])
                    .find(|s| !s.is_empty())
                    .unwrap_or("")
                    .to_string();
                if !name.is_empty() {
                    result.push((i + 1, "fn", name));
                }
            } else if let Some(rest) = trimmed.strip_prefix("type ") {
                let name = rest.split_whitespace().next().unwrap_or("").to_string();
                if !name.is_empty() {
                    result.push((i + 1, "type", name));
                }
            }
        } else if matches!(ext, "ts" | "tsx" | "js" | "jsx") {
            for kw in [
                "export function ",
                "export default function ",
                "function ",
                "export class ",
                "class ",
                "export interface ",
                "interface ",
                "export type ",
                "type ",
            ] {
                if let Some(rest) = trimmed.strip_prefix(kw) {
                    let name = rest
                        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
                        .next()
                        .unwrap_or("")
                        .to_string();
                    if !name.is_empty() {
                        let kind = if kw.contains("class") {
                            "class"
                        } else if kw.contains("interface") {
                            "interface"
                        } else if kw.contains("type") {
                            "type"
                        } else {
                            "fn"
                        };
                        result.push((i + 1, kind, name));
                    }
                    break;
                }
            }
        } else if matches!(ext, "java" | "c" | "cpp" | "h" | "hpp") {
            // crude: lines containing a type keyword followed by an identifier and '(' or '{'
            if trimmed.contains('(')
                && (trimmed.contains("void ")
                    || trimmed.contains("int ")
                    || trimmed.contains("public ")
                    || trimmed.contains("private ")
                    || trimmed.contains("static "))
            {
                // extract last identifier before '('
                if let Some(idx) = trimmed.rfind('(') {
                    let before = &trimmed[..idx];
                    let name = before
                        .split_whitespace()
                        .last()
                        .unwrap_or("")
                        .trim_matches('*')
                        .to_string();
                    if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                        result.push((i + 1, "fn", name));
                    }
                }
            }
        }
    }
    result
}

/// Declared symbol names in `content` for the given file extension. Used to
/// refuse a whole-file replacement that silently drops a function or type the
/// model never mentioned.
pub fn declared_names(content: &str, ext: &str) -> std::collections::BTreeSet<String> {
    symbols(content, ext)
        .into_iter()
        .map(|(_, _, name)| name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn declared_names_are_extracted_per_language() {
        let py = declared_names("def a():\n    pass\nclass B:\n    pass\n", "py");
        assert!(py.contains("a") && py.contains("B"));
        let rs = declared_names("pub fn go() {}\nstruct S;\n", "rs");
        assert!(rs.contains("go") && rs.contains("S"));
        assert!(declared_names("x = 1\n", "py").is_empty());
    }

    #[test]
    fn extracts_rust_symbols() {
        let dir = std::env::temp_dir().join("docode-outline-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lib.rs");
        fs::write(
            &path,
            "pub fn foo() {}\nstruct Bar {}\nimpl Bar {\n  pub fn baz(&self) {}\n}\n",
        )
        .unwrap();
        let out = outline(&dir, 100).unwrap();
        assert!(out.contains("lib.rs:1 fn foo"));
        assert!(out.contains("lib.rs:2 struct Bar"));
        assert!(out.contains("lib.rs:3 impl Bar"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn caps_output() {
        let dir = std::env::temp_dir().join("docode-outline-cap");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.rs");
        let mut s = String::new();
        for i in 0..50 {
            s.push_str(&format!("pub fn f{i}() {{}}\n"));
        }
        fs::write(&path, s).unwrap();
        let out = outline(&dir, 5).unwrap();
        assert_eq!(out.lines().count(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn noise_files_are_classified_and_skipped_by_outline_and_search() {
        assert!(is_noise_path("Cargo.lock"));
        assert!(is_noise_path("web/package-lock.json"));
        assert!(is_noise_path("dist/app.min.js"));
        assert!(is_noise_path("styles/site.min.css"));
        assert!(!is_noise_path("src/lock.rs"));
        assert!(!is_noise_path("web/app.js"));
        assert!(!is_noise_path("Cargo.lock.bak"));

        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.rs"), "pub fn keep_me() {}\n").unwrap();
        fs::write(
            dir.path().join("bundle.min.js"),
            "function noisy_bundle() {}\n",
        )
        .unwrap();
        fs::write(dir.path().join("Cargo.lock"), "needle = 1\n").unwrap();
        fs::write(dir.path().join("notes.txt"), "needle in notes\n").unwrap();

        let out = outline(dir.path(), 50).unwrap();
        assert!(out.contains("keep_me"), "{out}");
        assert!(!out.contains("noisy_bundle"), "{out}");

        let found = crate::files::search(dir.path(), "needle", ".", 4096, 100, 50).unwrap();
        let paths: Vec<&str> = found.iter().map(|m| m.path.as_str()).collect();
        assert!(paths.contains(&"notes.txt"), "{paths:?}");
        assert!(!paths.contains(&"Cargo.lock"), "{paths:?}");

        // Exact-path access still works: reading the lockfile by name is allowed.
        let explicit = crate::files::read(dir.path(), "Cargo.lock", 4096).unwrap();
        assert!(explicit.contains("needle"), "{explicit}");
    }
}

#[cfg(test)]
mod feature81_tests {
    use super::symbol_span;

    #[test]
    fn symbol_span_finds_rust_and_python_ranges() {
        let rust = "fn alpha() {\n    let _ = 1;\n}\n\nfn beta() {\n    let _ = 2;\n}\n";
        assert_eq!(symbol_span(rust, "rs", "beta"), Some((5, 7)));
        assert_eq!(symbol_span(rust, "rs", "missing"), None);
        let py = "def alpha():\n    return 1\n\ndef beta():\n    return 2\n\nx = 1\n";
        assert_eq!(symbol_span(py, "py", "beta"), Some((4, 5)));
    }
}

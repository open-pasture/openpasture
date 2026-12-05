//! Workspace invariant: inbound `Authorization` headers are parsed in one place.
//!
//! Server crates must read Bearer credentials through
//! `op_core::keys::bearer_token` (or `op_core::keys::parse_bearer`), not by
//! reading `header::AUTHORIZATION` directly or hand-stripping `"Bearer "` /
//! `"bearer "`. Divergent parsers caused the Astra 02 F16 collar report
//! rate-limit bypass (`d9eabc1`, `136098e`) when `limits.rs` and `device.rs`
//! disagreed on scheme casing and whitespace.

use std::path::{Path, PathBuf};

const ALLOWED: &str = "crates/op-core/src/keys.rs";

const FORBIDDEN_PATTERNS: &[(&str, &str)] = &[
    ("strip_prefix(\"Bearer", "hand-parses a Bearer prefix — use op_core::keys::bearer_token or parse_bearer"),
    ("strip_prefix(\"bearer", "hand-parses a Bearer prefix — use op_core::keys::bearer_token or parse_bearer"),
    ("eq_ignore_ascii_case(\"bearer", "hand-parses a Bearer scheme — use op_core::keys::bearer_token or parse_bearer"),
    (".get(header::AUTHORIZATION)", "reads Authorization directly — use op_core::keys::bearer_token(headers)"),
    (".get(axum::http::header::AUTHORIZATION)", "reads Authorization directly — use op_core::keys::bearer_token(headers)"),
    (".get(http::header::AUTHORIZATION)", "reads Authorization directly — use op_core::keys::bearer_token(headers)"),
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Lines in `src` that are non-test code (drops `#[cfg(test)]` items and `//` comments).
fn non_test_code_lines(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pending_cfg_test = false;
    let mut skip_depth: Option<i32> = None;

    for (idx, raw) in src.lines().enumerate() {
        let line_no = idx + 1;
        let code = raw.split("//").next().unwrap_or("");
        let trimmed = code.trim();

        if let Some(mut depth) = skip_depth {
            for ch in code.chars() {
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                }
            }
            if depth <= 0 {
                skip_depth = None;
            } else {
                skip_depth = Some(depth);
            }
            continue;
        }

        if trimmed.starts_with("#[cfg(test)]") {
            pending_cfg_test = true;
            continue;
        }
        if pending_cfg_test {
            let opens = code.chars().filter(|&c| c == '{').count() as i32;
            let closes = code.chars().filter(|&c| c == '}').count() as i32;
            if opens > 0 {
                pending_cfg_test = false;
                let depth = opens - closes;
                if depth > 0 {
                    skip_depth = Some(depth);
                }
                continue;
            }
            if trimmed.ends_with(';') {
                pending_cfg_test = false;
                continue;
            }
            continue;
        }

        out.push((line_no, code.to_owned()));
    }
    out
}

fn check_source(rel: &str, src: &str) -> Vec<String> {
    if rel == ALLOWED {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let lines = non_test_code_lines(src);
    for (line_no, line) in &lines {
        for (needle, reason) in FORBIDDEN_PATTERNS {
            if line.contains(needle) {
                hits.push(format!("{rel}:{line_no}: {reason}\n    {line}"));
            }
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains(".get(\"authorization\")") {
            hits.push(format!("{rel}:{line_no}: reads Authorization directly — use op_core::keys::bearer_token(headers)\n    {line}"));
        }
    }
    // Catch multiline `.get(\n  header::AUTHORIZATION)` chains too.
    let joined: String = lines.iter().map(|(_, l)| l.trim()).collect::<Vec<_>>().join(" ");
    let compact: String = joined.chars().filter(|c| !c.is_whitespace()).collect();
    if (compact.contains(".get(header::AUTHORIZATION)")
        || compact.contains(".get(axum::http::header::AUTHORIZATION)")
        || compact.contains(".get(http::header::AUTHORIZATION)")
        || compact.to_ascii_lowercase().contains(".get(\"authorization\")"))
        && hits.is_empty()
    {
        hits.push(format!("{rel}: reads Authorization header across lines — use op_core::keys::bearer_token(headers)"));
    }
    hits
}

#[test]
fn inbound_bearer_auth_goes_through_op_core_keys() {
    let root = repo_root();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        let src_dir = entry.path().join("src");
        if src_dir.is_dir() {
            collect_rs(&src_dir, &mut files);
        }
    }
    files.sort();
    assert!(!files.is_empty(), "expected crate source files under crates/");

    let mut violations = Vec::new();
    for file in files {
        let rel = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let src = std::fs::read_to_string(&file).unwrap();
        violations.extend(check_source(&rel, &src));
    }

    assert!(
        violations.is_empty(),
        "Inbound Bearer header parsing must go through op_core::keys::bearer_token (or parse_bearer):\n\n{}",
        violations.join("\n\n")
    );
}

#[test]
fn rule_catches_hand_rolled_bearer_parsers_and_ignores_cfg_test() {
    let bad = r#"
        fn given(headers: &HeaderMap) -> Option<&str> {
            headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
        }
        fn collar_key(h: &str) -> &str {
            if h.len() > 7 && h[..7].eq_ignore_ascii_case("bearer ") { &h[7..] } else { h }
        }
        #[cfg(test)]
        mod tests {
            fn ok_in_test(h: &HeaderMap) {
                let _ = h.get(header::AUTHORIZATION);
                let _ = "Bearer x".strip_prefix("Bearer ");
            }
        }
    "#;
    let hits = check_source("crates/op-server/src/example.rs", bad);
    assert_eq!(hits.len(), 3, "expected 3 hits (get AUTHORIZATION, strip_prefix, eq_ignore_ascii_case), got: {hits:?}");

    assert!(check_source(ALLOWED, bad).is_empty(), "op-core/src/keys.rs is the canonical parser");
}

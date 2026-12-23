//! Server crates build outbound HTTP clients and check public IPs through
//! `op_core::net`, never by hand.
//!
//! Past SSRF/redirect fixes had to be repeated across `61a5167`, `d9eabc1`,
//! and `136098e` (Astra 02 F12) because crates constructed raw
//! `reqwest::Client` instances or kept duplicate `is_public` / `PublicOnly`
//! copies that drifted behind `op_core::net`.

use std::path::{Path, PathBuf};

/// Walk `crates/*/src/**/*.rs` under `crates_dir`.
fn src_files(crates_dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(crates_dir).expect("crates dir").flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            walk(&src, &mut out);
        }
    }
    out.sort();
    out
}

/// Non-test, non-comment lines of a Rust source file: `(1-based line, code)`.
fn production_lines(src: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut in_test_cfg = false;
    let mut skip_depth: Option<i32> = None;

    for (idx, raw) in src.lines().enumerate() {
        let code = raw.split("//").next().unwrap_or("");
        let trimmed = code.trim();

        if let Some(mut depth) = skip_depth {
            for ch in code.chars() {
                match ch {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            skip_depth = if depth > 0 { Some(depth) } else { None };
            continue;
        }

        if trimmed.starts_with("#[cfg(test)]") {
            in_test_cfg = true;
            if let Some(open) = code.find('{') {
                let mut depth = 0i32;
                for ch in code[open..].chars() {
                    match ch {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                if depth > 0 {
                    skip_depth = Some(depth);
                }
                in_test_cfg = false;
            }
            continue;
        }

        if in_test_cfg {
            if trimmed.is_empty() || trimmed.starts_with("#[") {
                continue;
            }
            if let Some(open) = code.find('{') {
                let mut depth = 0i32;
                for ch in code[open..].chars() {
                    match ch {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                if depth > 0 {
                    skip_depth = Some(depth);
                }
                in_test_cfg = false;
                continue;
            }
            if trimmed.ends_with(';') {
                in_test_cfg = false;
            }
            continue;
        }

        out.push((idx + 1, code));
    }

    out
}

fn violations(crates_dir: &Path) -> Vec<String> {
    let mut bad = Vec::new();
    for path in src_files(crates_dir) {
        let rel = path.strip_prefix(crates_dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        if rel == "op-core/src/net.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read source");
        for (line_no, code) in production_lines(&text) {
            if code.contains("reqwest::Client::new") || code.contains("reqwest::Client::builder") || code.contains("reqwest::get(") {
                bad.push(format!(
                    "crates/{rel}:{line_no}: builds a reqwest client directly ({}); use op_core::net::client_builder() so hosted SSRF/redirect guards apply",
                    code.trim()
                ));
            }
            if code.contains("fn is_public(") {
                bad.push(format!("crates/{rel}:{line_no}: duplicates `is_public` ({}); use op_core::net::is_public instead", code.trim()));
            }
            if code.contains("struct PublicOnly") {
                bad.push(format!("crates/{rel}:{line_no}: duplicates `PublicOnly` ({}); use op_core::net::PublicOnly or op_core::net::is_public", code.trim()));
            }
        }
    }
    bad
}

#[test]
fn server_crates_use_op_core_net_for_outbound_http_and_ip_checks() {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates dir");
    let bad = violations(crates_dir);
    assert!(bad.is_empty(), "outbound HTTP / SSRF rule violations:\n{}", bad.join("\n"));
}

#[test]
fn rule_catches_raw_clients_and_duplicate_is_public_but_ignores_cfg_test() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("op-sample/src");
    std::fs::create_dir_all(&sample).unwrap();
    std::fs::write(
        sample.join("bad.rs"),
        r#"
fn client() -> reqwest::Client {
    reqwest::Client::builder().build().unwrap()
}
pub fn is_public(_ip: std::net::IpAddr) -> bool { false }
struct PublicOnly;

#[cfg(test)]
mod tests {
    fn ok_in_test() {
        let _ = reqwest::Client::new();
    }
}
"#,
    )
    .unwrap();

    let bad = violations(dir.path());
    assert_eq!(bad.len(), 3, "{bad:?}");
    assert!(bad[0].contains("op_core::net::client_builder()"));
    assert!(bad[1].contains("op_core::net::is_public"));
    assert!(bad[2].contains("op_core::net::PublicOnly"));
}

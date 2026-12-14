//! Server-lifetime background loops run under `Ctx::supervise`, never raw
//! `tokio::spawn`.
//!
//! Unsupervised loops die silently on panic, stay invisible to `/healthz` and
//! `/api/server`, and are not awaited by `Tasks::join` during shutdown (so
//! they can race SQLite's closing WAL checkpoint).

use std::path::{Path, PathBuf};

/// Bounded non-daemon helpers that legitimately contain `loop {` inside a
/// short-lived `tokio::spawn`:
/// - `op-core/src/tasks.rs`: the supervisor implementation itself.
/// - `op-core/src/store.rs`: `begin_immediate`'s 3-attempt `BEGIN IMMEDIATE`
///   retry task (must finish even if the caller drops its future).
/// - `op-brain/src/cli.rs`: bounded stderr pipe reader for one child process.
const ALLOWED_LOOP_SPAWNS: &[&str] = &["crates/op-core/src/tasks.rs", "crates/op-core/src/store.rs", "crates/op-brain/src/cli.rs"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn collect_crate_src_files(root: &Path) -> Vec<PathBuf> {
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
    let crates = root.join("crates");
    for entry in std::fs::read_dir(&crates).unwrap().flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            walk(&src, &mut out);
        }
    }
    out.sort();
    out
}

/// Mask comments and string/char literals with spaces (preserving newlines) so
/// pattern matching sees only Rust code while keeping original line numbers.
fn mask_non_code(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        // Line comment
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }
        // Block comment (nested)
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            let mut depth = 1usize;
            out.extend_from_slice(b"  ");
            i += 2;
            while i < b.len() && depth > 0 {
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                    depth += 1;
                    out.extend_from_slice(b"  ");
                    i += 2;
                } else if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                    depth -= 1;
                    out.extend_from_slice(b"  ");
                    i += 2;
                } else {
                    out.push(if b[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal: r#"..."# or br#"..."#
        if b[i] == b'r' && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            let mut j = i + 1;
            while j < b.len() && b[j] == b'#' {
                j += 1;
            }
            if j < b.len() && b[j] == b'"' {
                let hashes = j - (i + 1);
                for &ch in &b[i..=j] {
                    out.push(if ch == b'\n' { b'\n' } else { b' ' });
                }
                i = j + 1;
                while i < b.len() {
                    if b[i] == b'"' && i + hashes < b.len() && b[i + 1..=i + hashes].iter().all(|&c| c == b'#') {
                        out.resize(out.len() + 1 + hashes, b' ');
                        i += 1 + hashes;
                        break;
                    }
                    out.push(if b[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
                continue;
            }
        }
        // Normal string literal
        if b[i] == b'"' {
            out.push(b' ');
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' && i + 1 < b.len() {
                    out.push(b' ');
                    out.push(if b[i + 1] == b'\n' { b'\n' } else { b' ' });
                    i += 2;
                } else if b[i] == b'"' {
                    out.push(b' ');
                    i += 1;
                    break;
                } else {
                    out.push(if b[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
            }
            continue;
        }
        // Char literal (skip lifetimes like `'a` or `'static`)
        if b[i] == b'\'' {
            if i + 2 < b.len() && b[i + 1] != b'\\' && b[i + 2] == b'\'' {
                out.extend_from_slice(b"   ");
                i += 3;
                continue;
            }
            if i + 1 < b.len() && b[i + 1] == b'\\' {
                let mut j = i + 2;
                while j < b.len() && b[j] != b'\'' && b[j] != b'\n' {
                    j += 1;
                }
                if j < b.len() && b[j] == b'\'' {
                    out.resize(out.len() + (j - i + 1), b' ');
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap()
}

/// Mask `#[cfg(test)]` items (preserving newlines) so unit tests inside `src/`
/// are ignored while line numbers stay exact.
fn strip_cfg_test(code: &str) -> String {
    let mut out = code.as_bytes().to_vec();
    let mut pos = 0;
    while let Some(rel) = code[pos..].find("#[cfg(test)]") {
        let start = pos + rel;
        let mut i = start + "#[cfg(test)]".len();
        let bytes = code.as_bytes();
        // Skip attributes and header until `{` or `;`.
        while i < bytes.len() && bytes[i] != b'{' && bytes[i] != b';' {
            i += 1;
        }
        let end = if i < bytes.len() && bytes[i] == b'{' {
            let mut depth = 1usize;
            i += 1;
            while i < bytes.len() && depth > 0 {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            i
        } else {
            (i + 1).min(bytes.len())
        };
        for b in &mut out[start..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
        pos = end;
    }
    String::from_utf8(out).unwrap()
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let b = haystack.as_bytes();
    haystack.match_indices(word).any(|(i, _)| {
        let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        let end = i + word.len();
        let after_ok = end == b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        before_ok && after_ok
    })
}

/// Find unsupervised background daemon loops in one source file.
fn find_violations(rel_path: &str, src: &str) -> Vec<(usize, &'static str)> {
    if ALLOWED_LOOP_SPAWNS.contains(&rel_path) {
        return Vec::new();
    }
    let code = strip_cfg_test(&mask_non_code(src));
    let bytes = code.as_bytes();
    let mut violations = Vec::new();
    let mut search = 0;
    while let Some(rel) = code[search..].find("tokio::spawn(") {
        let start = search + rel;
        let open = start + "tokio::spawn(".len();
        let mut depth = 1usize;
        let mut i = open;
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let body = &code[open..i.saturating_sub(1)];
        let line = code[..start].bytes().filter(|&c| c == b'\n').count() + 1;
        let reason = if body.contains("on_shutdown(") {
            Some("listens for ctx.on_shutdown() inside raw tokio::spawn")
        } else if body.contains("time::interval(") {
            Some("runs a tokio::time::interval ticker inside raw tokio::spawn")
        } else if contains_word(body, "loop") {
            Some("runs a `loop` inside raw tokio::spawn")
        } else {
            None
        };
        if let Some(why) = reason {
            violations.push((line, why));
        }
        search = open;
    }
    violations
}

#[test]
fn background_loops_use_ctx_supervise() {
    let root = workspace_root();
    let mut hits = Vec::new();
    for path in collect_crate_src_files(&root) {
        let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let src = std::fs::read_to_string(&path).unwrap();
        for (line, why) in find_violations(&rel, &src) {
            hits.push(format!("{rel}:{line}: {why}"));
        }
    }
    assert!(
        hits.is_empty(),
        "Unsupervised background loops found.\n\
         Use `ctx.supervise(\"crate.job\", Some(every), |ctx| async move {{ ... }})` (crates/op-core/src/tasks.rs)\n\
         so crashes restart with backoff, `/healthz` and `/api/server` track the job, and shutdown joins it:\n  {}",
        hits.join("\n  ")
    );
}

#[test]
fn rule_catches_past_unsupervised_daemons_and_allows_supervised_and_oneshot() {
    // Pattern from e222e22 (op-fleet/src/firmware/rollout.rs) and d9eabc1 (missed op-alerts/src/brief_send.rs).
    let bad_rollout = r#"
pub fn spawn(ctx: &Ctx) {
    let ctx = ctx.clone();
    tokio::spawn(async move {
        loop {
            let _ = tick(&ctx).await;
            tokio::select! {
                _ = ctx.on_shutdown() => break,
                _ = tokio::time::sleep(TICK) => {}
            }
        }
    });
}
"#;
    assert!(!find_violations("crates/op-fleet/src/firmware/rollout.rs", bad_rollout).is_empty());

    let bad_interval = r#"
pub fn start(ctx: Ctx) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(20));
        while tick.tick().await.elapsed().is_zero() {}
    });
}
"#;
    assert!(!find_violations("crates/op-alerts/src/brief_send.rs", bad_interval).is_empty());

    // Fixed with ctx.supervise: allowed.
    let good_supervised = r#"
pub fn start(ctx: Ctx) {
    ctx.supervise("alerts.brief", Some(Duration::from_secs(20)), |ctx| async move {
        let mut tick = tokio::time::interval(Duration::from_secs(20));
        loop {
            tokio::select! {
                _ = ctx.on_shutdown() => break,
                _ = tick.tick() => { ctx.beat("alerts.brief"); }
            }
        }
    });
}
"#;
    assert!(find_violations("crates/op-alerts/src/brief_send.rs", good_supervised).is_empty());

    // Short-lived per-request spawn (no loop/interval/shutdown): allowed.
    let good_oneshot = r#"
pub fn kick(ctx: Ctx) {
    tokio::spawn(async move { refresh(&ctx).await });
}
"#;
    assert!(find_violations("crates/op-brain/src/detect.rs", good_oneshot).is_empty());
}

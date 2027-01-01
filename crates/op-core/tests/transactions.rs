//! SQLite transactions go through `op_core::store::begin_immediate` (writes)
//! or `op_core::store::begin_read` (read-only snapshots), never raw `.begin()`
//! or `.begin_with()`.
//!
//! A raw deferred `.begin()` that reads before writing fails immediately with
//! `SQLITE_BUSY` under contention instead of waiting on `busy_timeout`; and a
//! raw `.begin_with("BEGIN IMMEDIATE")` dropped mid-await leaves its pooled
//! connection at non-zero transaction depth (wedging every writer, `fa7cc86`).

use std::path::{Path, PathBuf};
use std::time::Duration;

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

fn mask_non_code(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }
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

fn strip_cfg_test(code: &str) -> String {
    let mut out = code.as_bytes().to_vec();
    let mut pos = 0;
    while let Some(rel) = code[pos..].find("#[cfg(test)]") {
        let start = pos + rel;
        let mut i = start + "#[cfg(test)]".len();
        let bytes = code.as_bytes();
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

/// Find raw `.begin()` / `.begin_with(` calls in one source file.
///
/// Inside `crates/op-core/src/store.rs`, only the canonical `begin_read` and
/// `begin_immediate` helper bodies may invoke `.begin()` / `.begin_with(`.
fn find_violations(rel_path: &str, src: &str) -> Vec<(usize, &'static str)> {
    let code = strip_cfg_test(&mask_non_code(src));
    let mut allowed_ranges: Vec<(usize, usize)> = Vec::new();
    if rel_path == "crates/op-core/src/store.rs" {
        for fn_sig in ["pub async fn begin_immediate(", "pub async fn begin_read("] {
            if let Some(start) = code.find(fn_sig)
                && let Some(brace_rel) = code[start..].find('{')
            {
                let bytes = code.as_bytes();
                let mut i = start + brace_rel + 1;
                let mut depth = 1usize;
                while i < bytes.len() && depth > 0 {
                    match bytes[i] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                allowed_ranges.push((start, i));
            }
        }
    }

    let mut violations = Vec::new();
    for (needle, label) in [(".begin()", "raw `.begin()`"), (".begin_with(", "raw `.begin_with(...)`")] {
        let mut search = 0;
        while let Some(rel) = code[search..].find(needle) {
            let pos = search + rel;
            if !allowed_ranges.iter().any(|&(s, e)| pos >= s && pos < e) {
                let line = code[..pos].bytes().filter(|&c| c == b'\n').count() + 1;
                violations.push((line, label));
            }
            search = pos + needle.len();
        }
    }
    violations.sort_by_key(|(line, _)| *line);
    violations
}

#[test]
fn transactions_use_store_helpers() {
    let root = workspace_root();
    let mut hits = Vec::new();
    for path in collect_crate_src_files(&root) {
        let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let src = std::fs::read_to_string(&path).unwrap();
        for (line, label) in find_violations(&rel, &src) {
            hits.push(format!("{rel}:{line}: {label}"));
        }
    }
    assert!(
        hits.is_empty(),
        "Raw SQLite transaction start found outside `op_core::store::{{begin_immediate, begin_read}}`.\n\
         Use `op_core::store::begin_immediate(pool)` for any write transaction, or\n\
         `op_core::store::begin_read(pool)` for a read-only snapshot (which cannot commit):\n  {}",
        hits.join("\n  ")
    );
}

#[test]
fn rule_catches_past_raw_begin_bugs() {
    // Pattern from 84e4ddc (crates/op-ingest/src/db.rs) and 1affa98 (crates/op-analytics/src/fleet.rs).
    let bad_db = r#"
pub async fn delete_collar(db: &SqlitePool, id: &str) -> anyhow::Result<bool> {
    let mut tx = db.begin().await?;
    tx.commit().await?;
    Ok(true)
}
"#;
    assert!(!find_violations("crates/op-ingest/src/db.rs", bad_db).is_empty());

    // Raw begin_with outside store.rs::begin_immediate (can leak transaction depth on drop, fa7cc86).
    let bad_custom = r#"
pub async fn write(db: &SqlitePool) -> anyhow::Result<()> {
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    tx.commit().await?;
    Ok(())
}
"#;
    assert!(!find_violations("crates/op-ingest/src/db.rs", bad_custom).is_empty());

    // Fixed with op_core::store::begin_immediate: allowed.
    let good = r#"
pub async fn delete_collar(db: &SqlitePool, id: &str) -> anyhow::Result<bool> {
    let mut tx = op_core::store::begin_immediate(db).await?;
    tx.commit().await?;
    Ok(true)
}
"#;
    assert!(find_violations("crates/op-ingest/src/db.rs", good).is_empty());
}

#[tokio::test]
async fn deferred_begin_fails_fast_on_read_then_write_contention_while_begin_immediate_waits() {
    let dir = tempfile::tempdir().unwrap();
    let store = op_core::Store::open(dir.path()).await.unwrap();
    let pool = store.pool().clone();

    // Writer A holds the write lock for 120 ms.
    let mut holder = op_core::store::begin_immediate(&pool).await.unwrap();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('tx_probe', '\"a\"')").execute(&mut *holder).await.unwrap();

    // A deferred `.begin()` that reads then tries to upgrade to a write fails
    // immediately with SQLITE_BUSY (ignoring busy_timeout).
    let mut deferred = pool.begin().await.unwrap();
    let _: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'tx_probe'").fetch_optional(&mut *deferred).await.unwrap();
    let err = sqlx::query("INSERT INTO settings (key, value) VALUES ('tx_probe_b', '\"b\"')")
        .execute(&mut *deferred)
        .await
        .expect_err("deferred upgrade under active writer must fail immediately with SQLITE_BUSY");
    assert!(op_core::store::is_busy(&err), "expected SQLITE_BUSY, got: {err}");
    deferred.rollback().await.unwrap();

    // Meanwhile `begin_immediate` waits for Writer A to commit, then commits cleanly.
    let release = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        holder.commit().await.unwrap();
    });
    let mut tx = op_core::store::begin_immediate(&pool).await.unwrap();
    let seen: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'tx_probe'").fetch_optional(&mut *tx).await.unwrap();
    assert_eq!(seen.as_deref(), Some("\"a\""));
    sqlx::query("INSERT INTO settings (key, value) VALUES ('tx_probe_b', '\"b\"')").execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    release.await.unwrap();
}

#[tokio::test]
async fn begin_read_holds_a_consistent_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let store = op_core::Store::open(dir.path()).await.unwrap();
    let pool = store.pool().clone();

    let mut w = op_core::store::begin_immediate(&pool).await.unwrap();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('snap', '\"v1\"')").execute(&mut *w).await.unwrap();
    w.commit().await.unwrap();

    // First SELECT anchors the WAL snapshot.
    let mut read = op_core::store::begin_read(&pool).await.unwrap();
    let before: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'snap'").fetch_one(&mut *read).await.unwrap();
    assert_eq!(before, "\"v1\"");

    // Concurrent write commits while the read snapshot is open.
    let mut w2 = op_core::store::begin_immediate(&pool).await.unwrap();
    sqlx::query("UPDATE settings SET value = '\"v2\"' WHERE key = 'snap'").execute(&mut *w2).await.unwrap();
    w2.commit().await.unwrap();

    // Snapshot still sees v1 until rolled back.
    let still: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'snap'").fetch_one(&mut *read).await.unwrap();
    assert_eq!(still, "\"v1\"");
    read.rollback().await.unwrap();

    let after: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'snap'").fetch_one(&pool).await.unwrap();
    assert_eq!(after, "\"v2\"");
}

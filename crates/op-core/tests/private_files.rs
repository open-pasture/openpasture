//! Files and directories created by server crates go through `op_core::perms`
//! (`0700` dirs, `0600` files on Unix), never raw `std::fs::write`,
//! `File::create`, `create_dir_all`, or hand-rolled `OpenOptionsExt::mode`.
//!
//! Data-dir contents (database, WAL, snapshots, keys, server.json, Parquet
//! telemetry, firmware cache, MCP token configs) are private to the owner
//! regardless of umask.

use std::path::{Path, PathBuf};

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

fn contains_word(haystack: &str, word: &str) -> bool {
    let b = haystack.as_bytes();
    haystack.match_indices(word).any(|(i, _)| {
        let before_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        let end = i + word.len();
        let after_ok = end == b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        before_ok && after_ok
    })
}

fn strip_cfg_test(code: &str) -> String {
    let mut out = code.as_bytes().to_vec();
    let bytes = code.as_bytes();
    let mut pos = 0;
    while let Some(rel) = code[pos..].find("#[cfg(") {
        let start = pos + rel;
        let attr_open = start + "#[cfg(".len();
        let mut depth = 1usize;
        let mut k = attr_open;
        while k < bytes.len() && depth > 0 {
            match bytes[k] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            k += 1;
        }
        let attr_body = &code[attr_open..k.saturating_sub(1)];
        if !contains_word(attr_body, "test") {
            pos = k;
            continue;
        }
        let mut i = k;
        while i < bytes.len() && bytes[i] != b'{' && bytes[i] != b';' {
            i += 1;
        }
        let end = if i < bytes.len() && bytes[i] == b'{' {
            let mut brace_depth = 1usize;
            i += 1;
            while i < bytes.len() && brace_depth > 0 {
                match bytes[i] {
                    b'{' => brace_depth += 1,
                    b'}' => brace_depth -= 1,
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

fn find_violations(rel_path: &str, src: &str) -> Vec<(usize, &'static str)> {
    if rel_path == "crates/op-core/src/perms.rs" {
        return Vec::new();
    }
    let code = strip_cfg_test(&mask_non_code(src));
    let mut violations = Vec::new();

    let direct_patterns: &[(&str, &str)] = &[
        ("fs::write(", "raw `fs::write` (use `op_core::perms::write_private`)"),
        ("fs::create_dir(", "raw `fs::create_dir` (use `op_core::perms::private_dir`)"),
        ("fs::create_dir_all(", "raw `fs::create_dir_all` (use `op_core::perms::private_dir`)"),
        ("File::create(", "raw `File::create` (use `op_core::perms::create_private`)"),
        ("File::create_new(", "raw `File::create_new` (use `op_core::perms::create_new_private`)"),
        ("OpenOptionsExt", "hand-rolled Unix file mode (use `op_core::perms`)"),
        ("set_permissions(", "hand-rolled `set_permissions` (use `op_core::perms`)"),
    ];

    for &(needle, why) in direct_patterns {
        let mut search = 0;
        while let Some(rel) = code[search..].find(needle) {
            let pos = search + rel;
            let line = code[..pos].bytes().filter(|&c| c == b'\n').count() + 1;
            violations.push((line, why));
            search = pos + needle.len();
        }
    }

    // `OpenOptions::new()` that creates or appends a file (non-creating
    // probes like `OpenOptions::new().read(true).write(true).open(...)` on an
    // existing lock file are allowed).
    let mut search = 0;
    while let Some(rel) = code[search..].find("OpenOptions::new()") {
        let pos = search + rel;
        let stmt_end = code[pos..].find(';').map(|k| pos + k).unwrap_or(code.len());
        // Look ahead slightly for multi-statement `let mut opts = OpenOptions::new(); opts.create(...)`
        let window_end = (stmt_end + 200).min(code.len());
        let window = &code[pos..window_end];
        if window.contains(".create(true)") || window.contains(".create_new(true)") || window.contains(".append(true)") {
            let line = code[..pos].bytes().filter(|&c| c == b'\n').count() + 1;
            violations.push((line, "creating/appending via raw `OpenOptions` (use `op_core::perms`)"));
        }
        search = pos + "OpenOptions::new()".len();
    }

    violations.sort_by_key(|(line, _)| *line);
    violations.dedup();
    violations
}

#[test]
fn server_crates_create_private_files_through_op_core_perms() {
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
        "Raw file/dir creation or duplicate 0600 helper found outside `crates/op-core/src/perms.rs`.\n\
         Use `op_core::perms::{{private_dir, write_private, create_private, create_new_private, append_private, open_rw_private}}`:\n  {}",
        hits.join("\n  ")
    );
}

#[test]
fn rule_catches_past_world_readable_writes_and_duplicate_0600_helpers() {
    // Pattern from d9eabc1 (instance.rs) and aad1ea0 (rollup.rs).
    let bad_write = r#"
pub fn save(dir: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("server.json"), data)
}
"#;
    assert_eq!(find_violations("crates/op-core/src/instance.rs", bad_write).len(), 2);

    // Pattern from ee51ff9 (op-fleet/src/keys.rs) and d9eabc1 (op-brain/src/claude.rs): duplicate 0600 helper.
    let dup_0600 = r#"
fn write_new(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path)
}
"#;
    assert!(!find_violations("crates/op-fleet/src/keys.rs", dup_0600).is_empty());

    // Fixed with op_core::perms: allowed.
    let good = r#"
pub fn save(dir: &Path, data: &[u8]) -> std::io::Result<()> {
    op_core::perms::private_dir(dir)?;
    op_core::perms::write_private(&dir.join("server.json"), data)
}
"#;
    assert!(find_violations("crates/op-core/src/instance.rs", good).is_empty());
}

#[cfg(unix)]
#[test]
fn instance_data_dir_lock_and_server_json_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let parent = tempfile::tempdir().unwrap();
    let data_dir = parent.path().join("farm-data");
    let _guard = op_core::instance::lock(&data_dir).unwrap();
    let info = op_core::instance::this_process();
    op_core::instance::write_server_file(&data_dir, &info).unwrap();

    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&data_dir), 0o700, "data_dir must be 0700");
    assert_eq!(mode(&data_dir.join(op_core::instance::LOCK_FILE)), 0o600, "server.lock must be 0600");
    assert_eq!(mode(&data_dir.join(op_core::instance::SERVER_FILE)), 0o600, "server.json must be 0600");

    // Nested private_dir creates every newly created intermediate folder as 0700 too.
    let nested = data_dir.join("telemetry").join("fixes");
    op_core::perms::private_dir(&nested).unwrap();
    assert_eq!(mode(&data_dir.join("telemetry")), 0o700, "intermediate dir must be 0700");
    assert_eq!(mode(&nested), 0o700, "leaf dir must be 0700");

    let file = nested.join("day.parquet");
    op_core::perms::write_private(&file, b"ok").unwrap();
    assert_eq!(mode(&file), 0o600, "write_private file must be 0600");
}

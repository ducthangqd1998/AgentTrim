//! Traversal limits and cancellation, reached quickly with small limits.

use super::*;
use std::fs;

fn source(provider: Provider, root: &Path) -> Source {
    Source {
        provider,
        root: root.to_owned(),
        exclusions: Vec::new(),
    }
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

const ID: &str = "11111111-2222-3333-4444-555555555555";

fn claude_root() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    write(&root.join(format!("projects/-w/{ID}.jsonl")), b"{}\n");
    write(
        &root.join(format!("projects/-w/{ID}/a/b/c/deep.txt")),
        b"deep",
    );
    (dir, root)
}

#[test]
fn a_folder_past_the_depth_limit_is_reported_and_not_counted() {
    let (_dir, root) = claude_root();
    let scan = |depth| {
        scan_with(
            &[source(Provider::Claude, &root)],
            &AtomicBool::new(false),
            |_, _| {},
            Limits {
                depth,
                entries: MAX_ENTRIES,
            },
        )
        .unwrap()
    };
    // Session folder contents start at depth 3: a (3), b (4), c (5).
    let full = scan(MAX_DEPTH);
    assert_eq!(full.entries[0].bytes, 3 + 4);
    assert!(!full.sources[0].issues.contains_key("depthLimit"));

    let shallow = scan(4);
    assert_eq!(shallow.entries[0].bytes, 3);
    assert_eq!(shallow.sources[0].issues.get("depthLimit"), Some(&1));
}

#[test]
fn the_entry_limit_stops_the_scan_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for index in 0..10 {
        write(
            &root.join(format!(
                "sessions/2026/01/01/rollout-2026-01-01T00-00-00-11111111-2222-3333-4444-{index:012}.jsonl"
            )),
            b"x",
        );
    }
    let inventory = scan_with(
        &[source(Provider::Codex, &root)],
        &AtomicBool::new(false),
        |_, _| {},
        Limits {
            depth: MAX_DEPTH,
            entries: 6,
        },
    )
    .unwrap();
    assert_eq!(inventory.sources[0].issues.get("entryLimit"), Some(&1));
    // sessions, 2026, 01, 01 use four entries; two rollouts fit.
    assert!(inventory.entries.len() < 10);
}

#[test]
fn a_cancelled_scan_returns_nothing() {
    let (_dir, root) = claude_root();
    let cancelled = AtomicBool::new(true);
    assert!(
        scan_with(
            &[source(Provider::Claude, &root)],
            &cancelled,
            |_, _| {},
            Limits::default()
        )
        .is_err()
    );
}

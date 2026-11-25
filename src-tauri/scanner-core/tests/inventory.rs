#![cfg(target_os = "linux")]

use agenttrim_scanner::{Mapping, Provider, Source, scan};
use rustix::fs::{CWD, FileType, Mode, mknodat};
use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::tempdir;

const ID: &str = "11111111-2222-3333-4444-555555555555";
const ID_OTHER: &str = "11111111-2222-3333-4444-555555555556";
const ID_INVALID: &str = "11111111-2222-3333-4444-555555555557";

fn write(path: &Path, prefix: &[u8], size: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut data = prefix.to_vec();
    assert!(size >= data.len());
    data.resize(size, b' ');
    fs::write(path, data).unwrap();
}

fn source(provider: Provider, root: &Path) -> Source {
    Source {
        provider,
        root: root.to_owned(),
        exclusions: vec![],
    }
}

fn session(id: &str) -> String {
    format!("rollout-2026-11-20T01-02-03-{id}.jsonl")
}

#[test]
fn baseline_totals_and_project_mapping() {
    let temp = tempdir().unwrap();
    let codex = temp.path().join("codex");
    let ag = temp.path().join("antigravity");
    let header = b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/work/atlas\"}}\n";
    write(
        &codex.join("sessions/2026/11/20").join(session(ID)),
        header,
        192,
    );
    write(
        &codex.join("archived_sessions").join(session(ID_OTHER)),
        header,
        256,
    );
    write(
        &codex.join("sessions/2026/11/20").join(session(ID_INVALID)),
        b"bad\n",
        64,
    );
    write(
        &ag.join("brain")
            .join(ID)
            .join(".system_generated/logs/transcript.jsonl"),
        b"",
        120,
    );
    write(&ag.join("brain").join(ID).join("plan.md"), b"", 40);
    let result = scan(
        &[
            source(Provider::Codex, &codex),
            source(Provider::Antigravity, &ag),
        ],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(result.entries.len(), 4);
    assert_eq!(
        result.entries.iter().map(|entry| entry.bytes).sum::<u64>(),
        672
    );
    assert_eq!(
        result
            .entries
            .iter()
            .filter(|entry| entry.project.as_deref() == Some("/work/atlas"))
            .map(|entry| entry.bytes)
            .sum::<u64>(),
        448
    );
    assert_eq!(
        result
            .entries
            .iter()
            .filter(|entry| entry.archived == Some(true))
            .count(),
        1
    );
    assert!(
        result
            .entries
            .iter()
            .any(|entry| entry.provider == Provider::Antigravity
                && entry.project.is_none()
                && entry.bytes == 160)
    );
    assert!(result.sources.iter().all(|coverage| coverage.recognized));
}

#[test]
fn groups_plain_and_compressed_but_measures_both_files() {
    let root = tempdir().unwrap();
    let plain = root.path().join("sessions").join(session(ID));
    write(
        &plain,
        b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/work/atlas\"}}\n",
        140,
    );
    write(&plain.with_extension("jsonl.zst"), b"", 42);
    write(
        &root
            .path()
            .join("sessions")
            .join(session(ID_OTHER))
            .with_extension("jsonl.zst"),
        b"",
        60,
    );
    let result = scan(
        &[source(Provider::Codex, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let pair = result
        .entries
        .iter()
        .find(|entry| entry.conversation_id == ID)
        .unwrap();
    let compressed = result
        .entries
        .iter()
        .find(|entry| entry.conversation_id == ID_OTHER)
        .unwrap();
    assert_eq!(pair.bytes, 182);
    assert_eq!(pair.paths.len(), 2);
    assert_eq!(pair.project.as_deref(), Some("/work/atlas"));
    assert_eq!(compressed.bytes, 60);
    assert!(matches!(compressed.mapping, Mapping::Compressed));
}

#[test]
fn skips_external_links_fifo_and_sensitive_paths() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let sentinel = outside.path().join("sentinel");
    let header = b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/outside/sentinel\"}}\n";
    write(&sentinel, header, 99);
    let sessions = root.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    symlink(&sentinel, sessions.join(session(ID))).unwrap();
    fs::hard_link(&sentinel, sessions.join(session(ID_OTHER))).unwrap();
    mknodat(
        CWD,
        sessions.join(session(ID_INVALID)),
        FileType::Fifo,
        Mode::RUSR | Mode::WUSR,
        0,
    )
    .unwrap();
    let ag = root.path().join("antigravity");
    write(
        &ag.join("brain").join(ID).join("auth.json"),
        b"synthetic",
        17,
    );
    write(
        &ag.join("brain").join(ID).join("notes.md"),
        b"synthetic",
        10,
    );
    let result = scan(
        &[
            source(Provider::Codex, root.path()),
            source(Provider::Antigravity, &ag),
        ],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(result.entries.len(), 2);
    let codex = result
        .entries
        .iter()
        .find(|entry| entry.provider == Provider::Codex)
        .unwrap();
    assert_eq!(codex.bytes, 99);
    assert!(codex.project.is_none());
    assert_eq!(
        result
            .entries
            .iter()
            .find(|entry| entry.provider == Provider::Antigravity)
            .unwrap()
            .bytes,
        10
    );
    assert!(result.sources[0].issues.contains_key("skippedLinkOrMount"));
    assert!(result.sources[0].issues.contains_key("skippedSpecialFile"));
    assert_eq!(&fs::read(&sentinel).unwrap()[..header.len()], header);
}

#[test]
fn honours_exclusions_cancellation_and_missing_layouts() {
    let root = tempdir().unwrap();
    write(
        &root.path().join("sessions/skip").join(session(ID)),
        b"",
        320,
    );
    let mut codex = source(Provider::Codex, root.path());
    codex.exclusions.push("sessions/skip".into());
    let cancel = AtomicBool::new(false);
    let result = scan(
        &[codex.clone(), source(Provider::Antigravity, root.path())],
        &cancel,
        |_, _| {},
    )
    .unwrap();
    assert!(result.entries.is_empty());
    assert!(result.sources[0].recognized);
    assert!(!result.sources[1].recognized);
    assert!(
        scan(&[codex], &cancel, |_, _| cancel
            .store(true, Ordering::Relaxed))
        .is_err()
    );
}

#[test]
fn maps_antigravity_projects_from_conversation_summaries_db() {
    let root = tempdir().unwrap();
    write(&root.path().join("brain").join(ID).join("plan.md"), b"", 80);
    write(
        &root.path().join("brain").join(ID_OTHER).join("notes.md"),
        b"",
        40,
    );
    let conn = rusqlite::Connection::open(root.path().join("conversation_summaries.db")).unwrap();
    conn.execute(
        "CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, workspace_uris TEXT NOT NULL)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO conversation_summaries (conversation_id, workspace_uris) VALUES (?1, ?2)",
        [ID, "[\"file:///work/demo%20app\"]"],
    )
    .unwrap();
    drop(conn);

    let result = scan(
        &[source(Provider::Antigravity, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let mapped = result
        .entries
        .iter()
        .find(|entry| entry.conversation_id == ID)
        .unwrap();
    let unmapped = result
        .entries
        .iter()
        .find(|entry| entry.conversation_id == ID_OTHER)
        .unwrap();
    assert_eq!(mapped.project.as_deref(), Some("/work/demo app"));
    assert!(matches!(mapped.mapping, Mapping::Recorded));
    assert!(unmapped.project.is_none());
    assert!(matches!(unmapped.mapping, Mapping::ProviderUnverified));
}

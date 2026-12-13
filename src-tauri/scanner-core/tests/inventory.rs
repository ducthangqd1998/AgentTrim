#![cfg(any(target_os = "linux", target_os = "macos", windows))]

use agenttrim_scanner::{Mapping, Provider, Source, scan};
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// A temporary directory named by its real path. The scanner refuses a root reached through a
/// link, and macOS temp paths start with the /var link.
struct Temp(#[allow(dead_code)] tempfile::TempDir, PathBuf);

impl Temp {
    fn path(&self) -> &Path {
        &self.1
    }
}

fn tempdir() -> Temp {
    let dir = tempfile::tempdir().unwrap();
    let path = fs::canonicalize(dir.path()).unwrap();
    Temp(dir, path)
}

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

/// A relative path as the scanner reports it, with the platform separator.
fn rel(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// Where the fixtures' projects live: an absolute path on the OS the tests run on. A path
/// without a drive is not absolute on Windows, so the scanner would not label it.
#[cfg(not(windows))]
const WORK: &str = "/work";
#[cfg(windows)]
const WORK: &str = r"C:\work";

/// The label the scanner gives the project folder `name` under WORK.
fn work(name: &str) -> String {
    format!("{WORK}{}{name}", std::path::MAIN_SEPARATOR)
}

/// A Codex rollout header recording the folder `name` under WORK as the working directory.
fn codex_header(name: &str) -> Vec<u8> {
    let cwd = serde_json::to_string(&work(name)).unwrap();
    format!("{{\"type\":\"session_meta\",\"payload\":{{\"cwd\":{cwd}}}}}\n").into_bytes()
}

/// A file URI for the folder `encoded` under WORK, as Antigravity records it.
fn work_uri(encoded: &str) -> String {
    let base = if cfg!(windows) {
        "file:///C:/work"
    } else {
        "file:///work"
    };
    format!("{base}/{encoded}")
}

fn session(id: &str) -> String {
    format!("rollout-2026-11-20T01-02-03-{id}.jsonl")
}

#[test]
fn baseline_totals_and_project_mapping() {
    let temp = tempdir();
    let codex = temp.path().join("codex");
    let ag = temp.path().join("antigravity");
    let header = codex_header("atlas");
    write(
        &codex.join("sessions/2026/11/20").join(session(ID)),
        &header,
        192,
    );
    write(
        &codex.join("archived_sessions").join(session(ID_OTHER)),
        &header,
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
            .filter(|entry| entry.project.as_deref() == Some(work("atlas").as_str()))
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
    let root = tempdir();
    let plain = root.path().join("sessions").join(session(ID));
    write(&plain, &codex_header("atlas"), 140);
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
    assert_eq!(pair.project.as_deref(), Some(work("atlas").as_str()));
    assert_eq!(compressed.bytes, 60);
    assert!(matches!(compressed.mapping, Mapping::Compressed));
}

#[cfg(unix)]
#[test]
fn skips_external_links_fifo_and_sensitive_paths() {
    let root = tempdir();
    let outside = tempdir();
    let sentinel = outside.path().join("sentinel");
    let header = b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/outside/sentinel\"}}\n";
    write(&sentinel, header, 99);
    let sessions = root.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    symlink(&sentinel, sessions.join(session(ID))).unwrap();
    fs::hard_link(&sentinel, sessions.join(session(ID_OTHER))).unwrap();
    let fifo = std::process::Command::new("mkfifo")
        .arg(sessions.join(session(ID_INVALID)))
        .status()
        .unwrap();
    assert!(fifo.success());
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
    let root = tempdir();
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
    let root = tempdir();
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
        [ID, &format!("[\"{}\"]", work_uri("demo%20app"))],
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
    assert_eq!(mapped.project.as_deref(), Some(work("demo app").as_str()));
    assert!(matches!(mapped.mapping, Mapping::Recorded));
    assert!(unmapped.project.is_none());
    assert!(matches!(unmapped.mapping, Mapping::ProviderUnverified));
}

fn summaries(path: &Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute(
        "CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, workspace_uris TEXT NOT NULL)",
        [],
    )
    .unwrap();
    conn
}

fn insert(conn: &rusqlite::Connection, id: &str, uri: &str) {
    conn.execute(
        "INSERT INTO conversation_summaries (conversation_id, workspace_uris) VALUES (?1, ?2)",
        [id, &format!("[\"{uri}\"]")],
    )
    .unwrap();
}

#[test]
fn reads_wal_summaries_without_touching_provider_sidecars() {
    let root = tempdir();
    write(&root.path().join("brain").join(ID).join("plan.md"), b"", 8);
    write(
        &root.path().join("brain").join(ID_OTHER).join("plan.md"),
        b"",
        8,
    );
    let db = root.path().join("conversation_summaries.db");
    let conn = summaries(&db);
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    insert(&conn, ID, &work_uri("checkpointed"));
    conn.pragma_update(None, "wal_checkpoint", "TRUNCATE")
        .unwrap();
    insert(&conn, ID_OTHER, &work_uri("in-wal"));
    let sidecars = |suffix: &str| {
        fs::read(
            root.path()
                .join(format!("conversation_summaries.db{suffix}")),
        )
        .unwrap()
    };
    let (wal, shm, main) = (sidecars("-wal"), sidecars("-shm"), sidecars(""));

    let result = scan(
        &[source(Provider::Antigravity, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let project = |id: &str| {
        result
            .entries
            .iter()
            .find(|entry| entry.conversation_id == id)
            .unwrap()
            .project
            .clone()
    };
    assert_eq!(project(ID).as_deref(), Some(work("checkpointed").as_str()));
    assert_eq!(project(ID_OTHER), None);
    assert_eq!(sidecars("-wal"), wal);
    assert_eq!(sidecars("-shm"), shm);
    assert_eq!(sidecars(""), main);
    drop(conn);
}

#[cfg(unix)]
#[test]
fn ignores_a_symlinked_summary_database() {
    let root = tempdir();
    let outside = tempdir();
    write(&root.path().join("brain").join(ID).join("plan.md"), b"", 8);
    let conn = summaries(&outside.path().join("summaries.db"));
    insert(&conn, ID, "file:///outside/sentinel");
    drop(conn);
    symlink(
        outside.path().join("summaries.db"),
        root.path().join("conversation_summaries.db"),
    )
    .unwrap();
    let result = scan(
        &[source(Provider::Antigravity, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert!(result.entries[0].project.is_none());
    assert!(
        result.sources[0]
            .issues
            .contains_key("unavailableProjectMetadata")
    );
}

#[test]
fn reports_sensitive_names_it_does_not_count() {
    let root = tempdir();
    write(
        &root.path().join("brain").join(ID).join("config.json"),
        b"",
        30,
    );
    write(&root.path().join("brain").join(ID).join("plan.md"), b"", 8);
    let result = scan(
        &[source(Provider::Antigravity, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(result.entries[0].bytes, 8);
    assert_eq!(
        result.sources[0].issues.get("skippedSensitiveName"),
        Some(&1)
    );
}

/// Runs everywhere, including Windows, where creating symbolic links needs a privilege.
#[test]
fn skips_hard_linked_files_and_reads_nothing_outside() {
    let root = tempdir();
    let outside = tempdir();
    let sentinel = outside.path().join("sentinel");
    write(
        &sentinel,
        b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/outside\"}}\n",
        77,
    );
    let sessions = root.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    fs::hard_link(&sentinel, sessions.join(session(ID))).unwrap();
    let result = scan(
        &[source(Provider::Codex, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(result.entries.len(), 1);
    assert_eq!(result.entries[0].bytes, 77);
    assert!(result.entries[0].project.is_none());
}

#[test]
fn merges_the_antigravity_conversation_store_with_brain_artifacts() {
    let root = tempdir();
    write(&root.path().join("brain").join(ID).join("plan.md"), b"", 10);
    write(
        &root.path().join("conversations").join(format!("{ID}.db")),
        b"",
        300,
    );
    write(
        &root
            .path()
            .join("conversations")
            .join(format!("{ID}.db-wal")),
        b"",
        20,
    );
    write(
        &root
            .path()
            .join("conversations")
            .join(format!("{ID_OTHER}.pb")),
        b"",
        50,
    );
    write(
        &root
            .path()
            .join("conversations")
            .join(format!("{ID}.{ID_OTHER}.tmp")),
        b"",
        999,
    );
    write(
        &root.path().join("conversations").join("notes.txt"),
        b"",
        999,
    );
    let result = scan(
        &[source(Provider::Antigravity, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let find = |id: &str| {
        result
            .entries
            .iter()
            .find(|entry| entry.conversation_id == id)
            .unwrap()
    };
    assert_eq!(result.entries.len(), 2);
    assert_eq!(find(ID).bytes, 330);
    assert_eq!(
        find(ID).paths,
        [
            rel(&format!("brain/{ID}")),
            rel(&format!("conversations/{ID}.db")),
            rel(&format!("conversations/{ID}.db-wal")),
        ]
    );
    assert_eq!(find(ID_OTHER).bytes, 50);
    assert!(result.sources[0].recognized);
}

#[test]
fn groups_claude_transcripts_subagents_and_file_history_by_session() {
    let root = tempdir();
    let folder = root.path().join("projects/-work-atlas");
    // The first records carry no working directory; a later one does.
    let cwd = serde_json::to_string(&work("atlas")).unwrap();
    let header = format!("{{\"type\":\"queue-operation\"}}\n{{\"type\":\"user\",\"cwd\":{cwd}}}\n");
    write(&folder.join(format!("{ID}.jsonl")), header.as_bytes(), 100);
    write(&folder.join(ID).join("subagents/agent-a1.jsonl"), b"", 40);
    write(&folder.join(ID).join("tool-results/out.txt"), b"", 7);
    write(
        &root.path().join("file-history").join(ID).join("a@v1"),
        b"",
        3,
    );
    // A transcript still being written, with no complete record, takes its folder's label.
    write(&folder.join(format!("{ID_OTHER}.jsonl")), b"{\"type\"", 20);
    // Memory and other files beside the transcripts are not conversations.
    write(&folder.join("memory/MEMORY.md"), b"", 999);
    write(&root.path().join("history.jsonl"), b"", 999);
    write(&root.path().join("sessions/123.json"), b"", 999);
    // File backups whose transcript is gone are still a session's storage.
    write(
        &root
            .path()
            .join("file-history")
            .join(ID_INVALID)
            .join("b@v1"),
        b"",
        5,
    );
    let result = scan(
        &[source(Provider::Claude, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let find = |id: &str| {
        result
            .entries
            .iter()
            .find(|entry| entry.conversation_id == id)
            .unwrap()
    };
    assert!(result.sources[0].recognized);
    assert_eq!(result.entries.len(), 3);
    let main = find(ID);
    assert_eq!(main.bytes, 150);
    assert_eq!(main.project.as_deref(), Some(work("atlas").as_str()));
    assert!(matches!(main.mapping, Mapping::Recorded));
    assert_eq!(
        main.paths,
        [
            rel(&format!("projects/-work-atlas/{ID}.jsonl")),
            rel(&format!("file-history/{ID}")),
            rel(&format!("projects/-work-atlas/{ID}")),
        ]
    );
    assert_eq!(
        find(ID_OTHER).project.as_deref(),
        Some(work("atlas").as_str())
    );
    let orphan = find(ID_INVALID);
    assert_eq!(orphan.bytes, 5);
    assert!(orphan.project.is_none());
    assert!(matches!(orphan.mapping, Mapping::NoMetadata));
    assert_eq!(
        result.sources[0].issues.get("unavailableProjectMetadata"),
        Some(&1)
    );
}

#[test]
fn a_claude_root_without_projects_is_not_recognized() {
    let root = tempdir();
    write(&root.path().join("settings.json"), b"", 10);
    let result = scan(
        &[source(Provider::Claude, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert!(!result.sources[0].recognized);
    assert!(result.entries.is_empty());
}

fn set_mtime(path: &Path, seconds: u64) {
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn dates_antigravity_conversations_by_their_summary() {
    // A migration copied every conversation file at COPIED; the summaries were written at
    // WRITTEN and keep each conversation's last step time.
    const LAST_STEP: u64 = 1_791_611_701; // 2026-10-10 05:55:01 UTC
    const COPIED: u64 = 1_793_270_460;
    const WRITTEN: u64 = COPIED + 100;
    let root = tempdir();
    let store = root.path().join("conversations");
    for id in [ID, ID_OTHER, ID_INVALID] {
        let file = store.join(format!("{id}.db"));
        write(&file, b"", 10);
        set_mtime(&file, COPIED);
    }
    // Written after the database: the summary row may predate this change.
    set_mtime(&store.join(format!("{ID_OTHER}.db")), WRITTEN + 60);

    let db = root.path().join("conversation_summaries.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, \
         workspace_uris TEXT NOT NULL, last_modified_time DATETIME NOT NULL)",
        [],
    )
    .unwrap();
    for (id, time) in [
        (ID, "2026-10-10 05:55:01.128477+00:00"),
        (ID_OTHER, "2026-10-10 05:55:01.128477+00:00"),
        (ID_INVALID, "0001-01-01 00:00:00+00:00"),
    ] {
        conn.execute(
            "INSERT INTO conversation_summaries VALUES (?1, '[\"file:///work\"]', ?2)",
            [id, time],
        )
        .unwrap();
    }
    drop(conn);
    set_mtime(&db, WRITTEN);

    let result = scan(
        &[source(Provider::Antigravity, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let modified = |id: &str| {
        result
            .entries
            .iter()
            .find(|entry| entry.conversation_id == id)
            .unwrap()
            .modified_at
    };
    assert_eq!(modified(ID), Some(LAST_STEP as i64));
    assert_eq!(modified(ID_OTHER), Some((WRITTEN + 60) as i64));
    assert_eq!(modified(ID_INVALID), Some(COPIED as i64));
}

// Gemini CLI: a synthetic fixture of the documented layout (docs/research.md, "Candidate providers").
const HASH_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const HASH_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn gemini_root() -> Temp {
    let root = tempdir();
    let chats = |hash: &str| root.path().join(hash).join("chats");
    // Message content that must never be read: a scanner that opened the file would not
    // change the result, so the test checks the measured length only.
    write(
        &chats(HASH_A).join("session-2026-11-30T10-16-92f625c6.json"),
        b"{\"sessionId\":\"secret\"}",
        120,
    );
    write(
        &chats(HASH_A).join("session-2026-12-01T08-00-e086460b.json"),
        b"{}",
        30,
    );
    write(
        &chats(HASH_B).join("session-2026-12-02T09-30-0a1b2c3d.json"),
        b"{}",
        50,
    );
    // Not sessions: input history, checkpoints, other files and folders.
    write(&root.path().join(HASH_A).join("logs.json"), b"[]", 999);
    write(&chats(HASH_A).join("checkpoint-tag.json"), b"{}", 999);
    write(&chats(HASH_A).join("notes.txt"), b"", 999);
    write(
        &root.path().join("not-a-hash/chats/session-x.json"),
        b"{}",
        999,
    );
    root
}

#[test]
fn measures_gemini_cli_sessions_without_project_metadata() {
    let root = gemini_root();
    let result = scan(
        &[source(Provider::Gemini, root.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert!(result.sources[0].recognized);
    let mut sizes: Vec<(String, u64)> = result
        .entries
        .iter()
        .map(|entry| (entry.conversation_id.clone(), entry.bytes))
        .collect();
    sizes.sort();
    assert_eq!(
        sizes,
        [
            ("session-2026-11-30T10-16-92f625c6".to_owned(), 120),
            ("session-2026-12-01T08-00-e086460b".to_owned(), 30),
            ("session-2026-12-02T09-30-0a1b2c3d".to_owned(), 50),
        ]
    );
    // The project hash cannot name a project: every session is Unassigned.
    assert!(result.entries.iter().all(|entry| entry.project.is_none()
        && matches!(entry.mapping, Mapping::ProviderUnverified)
        && entry.modified_at.is_some()));
    let first = result
        .entries
        .iter()
        .find(|entry| entry.bytes == 120)
        .unwrap();
    assert_eq!(
        first.paths,
        [rel(&format!(
            "{HASH_A}/chats/session-2026-11-30T10-16-92f625c6.json"
        ))]
    );
}

#[test]
fn gemini_cli_exclusions_links_an_empty_folder_and_cancel() {
    let root = gemini_root();
    let mut excluded = source(Provider::Gemini, root.path());
    excluded.exclusions = vec![PathBuf::from(HASH_B)];
    let result = scan(&[excluded], &AtomicBool::new(false), |_, _| {}).unwrap();
    assert_eq!(
        result.entries.iter().map(|entry| entry.bytes).sum::<u64>(),
        150
    );

    #[cfg(unix)]
    {
        let outside = tempdir();
        write(
            &outside.path().join("session-2026-01-01T00-00-aaaa.json"),
            b"{}",
            777,
        );
        symlink(
            outside.path().join("session-2026-01-01T00-00-aaaa.json"),
            root.path()
                .join(HASH_B)
                .join("chats/session-2026-01-01T00-00-aaaa.json"),
        )
        .unwrap();
        let linked = scan(
            &[source(Provider::Gemini, root.path())],
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        assert!(linked.entries.iter().all(|entry| entry.bytes != 777));
        assert!(linked.sources[0].issues.contains_key("skippedLinkOrMount"));
    }

    let empty = tempdir();
    let result = scan(
        &[source(Provider::Gemini, empty.path())],
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert!(result.sources[0].recognized);
    assert!(result.entries.is_empty());

    let cancelled = AtomicBool::new(true);
    assert!(
        scan(
            &[source(Provider::Gemini, root.path())],
            &cancelled,
            |_, _| {}
        )
        .is_err()
    );
}

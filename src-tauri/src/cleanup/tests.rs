use super::*;

#[test]
fn paths_must_stay_inside_the_root() {
    let root = Path::new("/data/root");
    assert!(inside(root, "sessions/a.jsonl").is_ok());
    assert!(inside(root, "../outside").is_err());
    assert!(inside(root, "/etc/passwd").is_err());
    assert!(inside(root, "").is_err());
    assert!(inside(root, "brain/./x").is_ok());
}

fn entry(provider: Provider, id: &str, paths: &[String]) -> Entry {
    Entry {
        provider,
        conversation_id: id.to_owned(),
        project: None,
        bytes: 0,
        modified_at: None,
        paths: paths.to_vec(),
        archived: None,
        mapping: agenttrim_scanner::Mapping::NoMetadata,
    }
}

#[test]
fn claude_sessions_move_into_the_backup_and_open_ones_are_detected() {
    let root = tempfile::tempdir().unwrap();
    let staging = tempfile::tempdir().unwrap();
    let id = "11111111-2222-3333-4444-555555555555";
    let open = "11111111-2222-3333-4444-555555555556";
    let stale = "11111111-2222-3333-4444-555555555557";
    let paths = [
        format!("file-history/{id}"),
        format!("projects/-work/{id}"),
        format!("projects/-work/{id}.jsonl"),
    ];
    for (relative, file) in [(&paths[0], "a@v1"), (&paths[1], "subagents/agent-a.jsonl")] {
        let path = root.path().join(relative).join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }
    fs::write(root.path().join(&paths[2]), b"{}\n").unwrap();
    fs::create_dir_all(root.path().join("sessions")).unwrap();
    let record = |pid: u32, session: &str| {
        serde_json::json!({ "pid": pid, "sessionId": session, "cwd": "/work" }).to_string()
    };
    fs::write(
        root.path().join("sessions/1.json"),
        record(std::process::id(), open),
    )
    .unwrap();
    // A record left behind by a process that has exited.
    fs::write(
        root.path().join("sessions/2.json"),
        record(u32::MAX - 1, stale),
    )
    .unwrap();
    assert_eq!(
        claude_open_sessions(root.path()),
        HashSet::from([open.to_owned()])
    );

    let entry = entry(Provider::Claude, id, &paths);
    move_aside(
        root.path(),
        staging.path(),
        &entry,
        Provider::Claude,
        |_| true,
    )
    .unwrap();
    for relative in &paths {
        assert!(!root.path().join(relative).exists());
        assert!(staging.path().join("claude").join(relative).exists());
    }
    assert!(
        staging
            .path()
            .join("claude")
            .join(&paths[1])
            .join("subagents/agent-a.jsonl")
            .is_file()
    );
    // Memory and the session registry are untouched.
    assert!(root.path().join("sessions/1.json").is_file());
}

/// Runs the real Codex app server against a throwaway CODEX_HOME.
/// `cargo test -- --ignored codex_deletes_a_thread`
#[test]
#[ignore = "needs the Codex CLI"]
fn codex_deletes_a_thread_and_the_backup_keeps_it() {
    let home = tempfile::tempdir().unwrap();
    let staging = tempfile::tempdir().unwrap();
    let id = "019aa000-1111-7222-8333-444455556666";
    let relative = format!("sessions/2026/12/05/rollout-2026-12-05T10-00-00-{id}.jsonl");
    let rollout = home.path().join(&relative);
    fs::create_dir_all(rollout.parent().unwrap()).unwrap();
    let header = serde_json::json!({"timestamp": "2026-12-05T10:00:00.000Z", "type": "session_meta",
        "payload": {"id": id, "session_id": id, "timestamp": "2026-12-05T10:00:00.000Z", "cwd": "/tmp/demo",
            "originator": "codex_cli_rs", "cli_version": "0.171.0", "source": "cli", "model_provider": "openai"}});
    let message = serde_json::json!({"timestamp": "2026-12-05T10:00:00.000Z", "type": "event_msg",
        "payload": {"type": "user_message", "message": "hello", "images": []}});
    fs::write(&rollout, format!("{header}\n{message}\n")).unwrap();
    let entry = entry(Provider::Codex, id, std::slice::from_ref(&relative));
    let codex = find_codex(&std::env::var_os("HOME").map(PathBuf::from).unwrap()).unwrap();

    back_up(home.path(), staging.path(), &entry, Provider::Codex).unwrap();
    let outcome = codex_delete(&codex, home.path(), &[id], &mut |_, _, _| {});
    assert!(matches!(outcome.as_slice(), [Ok(())]), "{outcome:?}");
    gone(home.path(), &entry, &["sessions"]).unwrap();
    assert!(staging.path().join("codex").join(&relative).is_file());
    // An unknown thread is refused, not silently ignored.
    let missing = codex_delete(
        &codex,
        home.path(),
        &["019aa000-1111-7222-8333-000000000000"],
        &mut |_, _, _| {},
    );
    assert!(missing[0].is_err(), "{missing:?}");
}

/// Codex compresses old rollouts to `.jsonl.zst`, and keeps archived ones apart. Both must
/// delete like plain ones. Needs the Codex CLI and `zstd` on PATH.
/// `cargo test -- --ignored codex_deletes_compressed`
#[test]
#[ignore = "needs the Codex CLI and zstd"]
fn codex_deletes_compressed_and_archived_threads() {
    let home = tempfile::tempdir().unwrap();
    let staging = tempfile::tempdir().unwrap();
    let codex = find_codex(&std::env::var_os("HOME").map(PathBuf::from).unwrap()).unwrap();
    let cases = [
        ("019aa000-1111-7222-8333-444455550001", "sessions", true),
        (
            "019aa000-1111-7222-8333-444455550002",
            "archived_sessions",
            false,
        ),
    ];
    let mut entries = Vec::new();
    for (id, folder, compress) in cases {
        let dir = if folder == "sessions" {
            format!("{folder}/2026/11/01")
        } else {
            folder.to_owned()
        };
        let plain = format!("{dir}/rollout-2026-11-01T10-00-00-{id}.jsonl");
        let path = home.path().join(&plain);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let header = serde_json::json!({"timestamp": "2026-11-01T10:00:00.000Z", "type": "session_meta",
            "payload": {"id": id, "session_id": id, "timestamp": "2026-11-01T10:00:00.000Z", "cwd": "/tmp/demo",
                "originator": "codex_cli_rs", "cli_version": "0.171.0", "source": "cli", "model_provider": "openai"}});
        let message = serde_json::json!({"timestamp": "2026-11-01T10:00:00.000Z", "type": "event_msg",
            "payload": {"type": "user_message", "message": "hello", "images": []}});
        fs::write(&path, format!("{header}\n{message}\n")).unwrap();
        let relative = if compress {
            let status = Command::new("zstd")
                .args(["-q", "--rm"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success());
            format!("{plain}.zst")
        } else {
            plain
        };
        entries.push(entry(Provider::Codex, id, &[relative]));
    }
    for entry in &entries {
        back_up(home.path(), staging.path(), entry, Provider::Codex).unwrap();
    }
    let ids: Vec<&str> = cases.iter().map(|(id, _, _)| *id).collect();
    let outcome = codex_delete(&codex, home.path(), &ids, &mut |_, _, _| {});
    assert!(outcome.iter().all(Result::is_ok), "{outcome:?}");
    for entry in &entries {
        gone(home.path(), entry, &["sessions", "archived_sessions"]).unwrap();
        assert!(staging.path().join("codex").join(&entry.paths[0]).is_file());
    }
}

/// Runs the real Antigravity CLI against a throwaway app data folder under ~/.gemini,
/// which agy requires. `cargo test -- --ignored antigravity_cleans`
#[test]
#[ignore = "needs the Antigravity CLI"]
fn antigravity_cleans_a_conversation_and_artifacts_move_aside() {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap();
    let agy = find_agy(&home).unwrap();
    let name = format!("agenttrim-test-{}", std::process::id());
    let root = home.join(".gemini").join(&name);
    // Same volume as `root`: across volumes `move_aside` sends files straight to the Trash,
    // and /tmp is often a separate tmpfs.
    let staging = tempfile::tempdir_in(home.join(".gemini")).unwrap();
    let id = "05db5406-2848-46de-8dd4-3c4093650c2b";
    fs::create_dir_all(root.join("conversations")).unwrap();
    fs::create_dir_all(root.join("brain").join(id)).unwrap();
    fs::write(root.join("brain").join(id).join("plan.md"), "plan").unwrap();
    // A minimal conversation store the CLI recognizes.
    let db = rusqlite_free_db(&root.join("conversations").join(format!("{id}.db")));
    let entry = entry(
        Provider::Antigravity,
        id,
        &[format!("brain/{id}"), format!("conversations/{id}.db")],
    );
    let result = (|| {
        db?;
        back_up(&root, staging.path(), &entry, Provider::Antigravity)?;
        agy_clean(&agy, &name, id)?;
        gone(&root, &entry, &["conversations"])?;
        move_aside(
            &root,
            staging.path(),
            &entry,
            Provider::Antigravity,
            |path| in_scope(path, "brain"),
        )?;
        Ok::<_, String>(())
    })();
    let _ = fs::remove_dir_all(&root);
    result.unwrap();
    assert!(
        staging
            .path()
            .join("antigravity/brain")
            .join(id)
            .join("plan.md")
            .is_file()
    );
    assert!(
        staging
            .path()
            .join("antigravity/conversations")
            .join(format!("{id}.db"))
            .is_file()
    );
}

/// Copies a real conversation store file when one is named in AGENTTRIM_AGY_SAMPLE.
fn rusqlite_free_db(target: &Path) -> Result<(), String> {
    let sample = std::env::var_os("AGENTTRIM_AGY_SAMPLE")
        .ok_or("Set AGENTTRIM_AGY_SAMPLE to a copy of an Antigravity conversation .db file.")?;
    fs::copy(sample, target)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[test]
fn only_uuids_are_accepted() {
    assert!(is_uuid("01a24468-604a-72a0-8da5-31b65348c3d4"));
    assert!(!is_uuid("01a24468-604a-72a0-8da5-31b65348c3d"));
    assert!(!is_uuid("--yes"));
    assert!(!is_uuid("01a24468-604a-72a0-8da5-31b65348c3dZ"));
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn set_mtime(path: &Path, seconds: i64) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds as u64))
        .unwrap();
}

#[test]
fn entries_changed_or_gone_since_the_scan_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let nested = root.path().join("projects/-work/a/subagents/agent.jsonl");
    fs::create_dir_all(nested.parent().unwrap()).unwrap();
    fs::write(&nested, b"x").unwrap();
    fs::write(root.path().join("projects/-work/a.jsonl"), b"x").unwrap();
    let id = "11111111-2222-3333-4444-555555555555";
    let paths = [
        "projects/-work/a.jsonl".to_owned(),
        "projects/-work/a".to_owned(),
    ];
    let current = entry(Provider::Claude, id, &paths);
    let scanned_at = now_secs() + 10;
    assert!(unchanged(root.path(), &current, scanned_at).is_ok());

    // A file deep inside a folder changed after the scan began.
    set_mtime(&nested, scanned_at + 60);
    let error = unchanged(root.path(), &current, scanned_at).unwrap_err();
    assert!(error.contains("changed since the scan"), "{error}");

    // Deleted already, for example by an earlier cleanup of the same snapshot.
    let deleted = entry(Provider::Claude, id, &["projects/-gone/a.jsonl".to_owned()]);
    let error = unchanged(root.path(), &deleted, scanned_at).unwrap_err();
    assert!(error.contains("already gone"), "{error}");
}

#[test]
#[cfg(unix)]
fn a_folder_swapped_for_a_link_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("a.jsonl"), b"x").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("projects")).unwrap();
    assert!(inside(root.path(), "projects/a.jsonl").is_err());
    assert!(
        unchanged(
            root.path(),
            &entry(
                Provider::Claude,
                "11111111-2222-3333-4444-555555555555",
                &["projects/a.jsonl".to_owned()],
            ),
            i64::MAX,
        )
        .is_err()
    );
    assert!(inside(root.path(), "sessions/a.json").is_ok());
}

#[test]
#[cfg(unix)]
fn a_provider_tool_that_hangs_is_stopped() {
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let start = std::time::Instant::now();
    assert!(wait_or_kill(&mut child, Duration::from_millis(200)).is_err());
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(child.try_wait().unwrap().is_some());
}

#[test]
#[cfg(unix)]
fn a_partly_deleted_conversation_keeps_its_backup() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let staging = tempfile::tempdir().unwrap();
    let tools = tempfile::tempdir().unwrap();
    let id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let paths = [
        format!("conversations/{id}.db"),
        format!("conversations/{id}.db-wal"),
    ];
    fs::create_dir_all(root.path().join("conversations")).unwrap();
    for path in &paths {
        fs::write(root.path().join(path), b"data").unwrap();
    }
    // An agy that deletes the database but leaves its write-ahead log behind.
    let agy = tools.path().join("agy");
    fs::write(
        &agy,
        format!(
            "#!/bin/sh\nrm -f '{}/conversations/'\"$5\".db\n",
            root.path().display()
        ),
    )
    .unwrap();
    fs::set_permissions(&agy, fs::Permissions::from_mode(0o755)).unwrap();
    let job = Job {
        tool: Ok(agy),
        app_data_dir: Some("antigravity".into()),
        ..test_job(
            Provider::Antigravity,
            root.path(),
            vec![entry(Provider::Antigravity, id, &paths)],
            &[],
        )
    };
    let Outcome { done, failed, .. } =
        delete_backed_up(&job, staging.path(), &mut |_, _, _| {}).unwrap();
    assert!(done.is_empty());
    assert_eq!(failed.len(), 1);
    let staged = staging.path().join("antigravity");
    // The deleted database survives only in the backup, so its copy stays there.
    assert!(!root.path().join(&paths[0]).exists());
    assert_eq!(fs::read(staged.join(&paths[0])).unwrap(), b"data");
    // The log is still in place, so its copy is dropped.
    assert!(root.path().join(&paths[1]).exists());
    assert!(!staged.join(&paths[1]).exists());
}

fn test_job(provider: Provider, root: &Path, entries: Vec<Entry>, exclusions: &[&str]) -> Job {
    Job {
        provider,
        root: root.to_owned(),
        exclusions: exclusions.iter().map(PathBuf::from).collect(),
        entries,
        skipped: Vec::new(),
        tool: Ok(PathBuf::from("/nonexistent/provider-tool")),
        app_data_dir: Some("antigravity".into()),
        scanned_at: now_secs() + 10,
        codex_delete: |_, _, ids, _| {
            panic!("no provider call expected, got {ids:?}");
        },
        pinned: HashSet::new(),
    }
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// Scans one source with the real scanner.
fn scan_source(provider: Provider, root: &Path, exclusions: &[&str]) -> Vec<Entry> {
    let source = agenttrim_scanner::Source {
        provider,
        root: root.to_owned(),
        exclusions: exclusions.iter().map(PathBuf::from).collect(),
    };
    agenttrim_scanner::scan(
        &[source],
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap()
    .entries
}

#[test]
fn a_read_only_provider_is_never_cleaned_even_with_a_tool() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let relative = "0123456789abcdef/chats/session-a.json".to_owned();
    write(&root.join(&relative), b"{}");
    let staging = tempfile::tempdir().unwrap();
    let mut job = test_job(
        Provider::Gemini,
        &root,
        vec![entry(
            Provider::Gemini,
            "session-a",
            std::slice::from_ref(&relative),
        )],
        &[],
    );
    job.tool = Ok(PathBuf::from("/bin/true"));
    let outcome = delete_backed_up(&job, staging.path(), &mut |_, _, _| {}).unwrap();
    assert!(outcome.done.is_empty());
    assert_eq!(outcome.failed[0].reason, crate::error::READ_ONLY);
    assert!(root.join(&relative).is_file());
}

/// S01: a folder that holds an excluded path is never moved, for every provider whose
/// cleanup moves folders. A sibling whose name only starts like the exclusion is not
/// protected.
#[test]
fn an_excluded_subfolder_is_never_moved() {
    let protected = "11111111-2222-3333-4444-555555555555";
    let sibling = "11111111-2222-3333-4444-666666666666";
    for (provider, base) in [
        (Provider::Claude, "projects/-work"),
        (Provider::Antigravity, "brain"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let staging = tempfile::tempdir().unwrap();
        write(
            &root.join(format!("{base}/{protected}/counted.txt")),
            b"abc",
        );
        let keep = root.join(format!("{base}/{protected}/excluded/keep.txt"));
        write(&keep, b"keep me");
        // Starts like the exclusion but is another folder: counted, not excluded.
        write(
            &root.join(format!("{base}/{protected}/excluded-old/old.txt")),
            b"old",
        );
        write(
            &root.join(format!("{base}/{sibling}/excluded-old/old.txt")),
            b"old",
        );
        let exclusions = [format!("{base}/{protected}/excluded")];
        let exclusions: Vec<&str> = exclusions.iter().map(String::as_str).collect();

        let entries = scan_source(provider, &root, &exclusions);
        let find = |id: &str| {
            entries
                .iter()
                .find(|entry| entry.conversation_id == id)
                .unwrap()
                .clone()
        };
        // The scanner counts only what is not excluded.
        assert_eq!(find(protected).bytes, 6, "{provider:?}");
        assert_eq!(find(sibling).bytes, 3, "{provider:?}");

        // The plan takes the protected conversation out before anything runs.
        let (allowed, skipped) =
            split_protected(vec![find(protected), find(sibling)], &to_paths(&exclusions));
        assert_eq!(allowed.len(), 1);
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].0.conversation_id, protected);

        // Execution checks again, even when handed the whole selection.
        let job = test_job(
            provider,
            &root,
            vec![find(protected), find(sibling)],
            &exclusions,
        );
        let outcome = delete_backed_up(&job, staging.path(), &mut |_, _, _| {}).unwrap();
        assert_eq!(fs::read(&keep).unwrap(), b"keep me", "{provider:?}");
        assert!(
            root.join(format!("{base}/{protected}/counted.txt"))
                .is_file()
        );
        assert_eq!(outcome.skipped.len(), 1);
        assert_eq!(outcome.skipped[0].conversation_id, protected);
        assert!(outcome.skipped[0].reason.contains("excluded"));
        assert!(outcome.failed.is_empty(), "{:?}", outcome.failed);
        // The sibling went into the backup as usual.
        assert_eq!(outcome.done.len(), 1);
        assert!(!root.join(format!("{base}/{sibling}")).exists());
        assert!(
            staging
                .path()
                .join(folder_name(provider))
                .join(format!("{base}/{sibling}/excluded-old/old.txt"))
                .is_file()
        );
    }
}

fn to_paths(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn exclusions_compare_whole_components() {
    let id = "11111111-2222-3333-4444-555555555555";
    let claude = entry(Provider::Claude, id, &[format!("projects/-w/{id}")]);
    let inside_folder = to_paths(&[&format!("projects/-w/{id}/excluded")]);
    assert!(protected_path(&claude, &inside_folder).is_some());
    let prefix_only = to_paths(&[&format!("projects/-w/{id}-old")]);
    assert!(protected_path(&claude, &prefix_only).is_none());
    let above = to_paths(&["projects/-w"]);
    assert!(protected_path(&claude, &above).is_some());
    assert!(protected_path(&claude, &[]).is_none());
}

#[test]
fn a_job_with_every_conversation_excluded_is_blocked() {
    let id = "11111111-2222-3333-4444-555555555555";
    let mut job = test_job(Provider::Claude, Path::new("/x"), Vec::new(), &[]);
    job.skipped = vec![(entry(Provider::Claude, id, &[]), "excluded".into())];
    assert!(blocker(&job).unwrap().contains("excluded path"));
}

// ---- Codex: other threads a deletion can take along (S08) -------------------------

const PARENT: &str = "019aa000-1111-7222-8333-000000000001";
const CHILD: &str = "019aa000-1111-7222-8333-000000000002";
const OTHER: &str = "019aa000-1111-7222-8333-000000000003";

thread_local! {
    static CALLS: std::cell::RefCell<Vec<Vec<String>>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn rollout_path(id: &str) -> String {
    format!("sessions/2026/11/01/rollout-2026-11-01T10-00-00-{id}.jsonl")
}

/// A Codex that deletes each requested thread and, for the parent, its child thread.
fn fake_codex(
    _: &Path,
    home: &Path,
    ids: &[&str],
    _: &mut dyn FnMut(usize, usize, &str),
) -> Vec<Result<(), String>> {
    CALLS.with(|calls| {
        calls
            .borrow_mut()
            .push(ids.iter().map(|id| (*id).to_owned()).collect())
    });
    ids.iter()
        .map(|id| {
            let _ = fs::remove_file(home.join(rollout_path(id)));
            if *id == PARENT {
                let _ = fs::remove_file(home.join(rollout_path(CHILD)));
            }
            Ok(())
        })
        .collect()
}

fn codex_home() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for id in [PARENT, CHILD, OTHER] {
        write(&root.join(rollout_path(id)), id.as_bytes());
    }
    (dir, root)
}

#[test]
fn threads_codex_removes_with_the_selection_stay_in_the_backup() {
    CALLS.with(|calls| calls.borrow_mut().clear());
    let (_dir, root) = codex_home();
    let staging = tempfile::tempdir().unwrap();
    let mut job = test_job(
        Provider::Codex,
        &root,
        vec![entry(Provider::Codex, PARENT, &[rollout_path(PARENT)])],
        &[],
    );
    job.codex_delete = fake_codex;
    let outcome = delete_backed_up(&job, staging.path(), &mut |_, _, _| {}).unwrap();
    assert_eq!(outcome.done.len(), 1);
    assert_eq!(outcome.also_removed, [CHILD]);
    let staged = staging.path().join("codex");
    // Both deleted rollouts can be put back; the untouched one is not duplicated.
    assert_eq!(
        fs::read(staged.join(rollout_path(PARENT))).unwrap(),
        PARENT.as_bytes()
    );
    assert_eq!(
        fs::read(staged.join(rollout_path(CHILD))).unwrap(),
        CHILD.as_bytes()
    );
    assert!(!staged.join(rollout_path(OTHER)).exists());
    assert!(root.join(rollout_path(OTHER)).is_file());
}

#[test]
fn a_pinned_thread_codex_removes_with_its_parent_is_put_back() {
    CALLS.with(|calls| calls.borrow_mut().clear());
    let (_dir, root) = codex_home();
    let staging = tempfile::tempdir().unwrap();
    let mut job = test_job(
        Provider::Codex,
        &root,
        vec![entry(Provider::Codex, PARENT, &[rollout_path(PARENT)])],
        &[],
    );
    job.codex_delete = fake_codex;
    job.pinned = HashSet::from([CHILD.to_owned()]);
    let outcome = delete_backed_up(&job, staging.path(), &mut |_, _, _| {}).unwrap();
    assert_eq!(outcome.done.len(), 1);
    assert!(outcome.also_removed.is_empty());
    assert_eq!(outcome.restored, [CHILD]);
    assert_eq!(
        fs::read(root.join(rollout_path(CHILD))).unwrap(),
        CHILD.as_bytes()
    );
    assert!(!root.join(rollout_path(PARENT)).exists());
    // A file already back in place is never overwritten.
    write(&root.join(rollout_path(CHILD)), b"newer");
    let rest = vec![rollout_path(CHILD)];
    assert!(put_back_codex(&root, staging.path(), &rest, CHILD).is_err());
    assert_eq!(fs::read(root.join(rollout_path(CHILD))).unwrap(), b"newer");
}

#[test]
fn codex_is_not_asked_when_another_thread_cannot_be_backed_up() {
    CALLS.with(|calls| calls.borrow_mut().clear());
    let (_dir, root) = codex_home();
    let staging = tempfile::tempdir().unwrap();
    // A folder in the way makes the backup of one other rollout fail.
    fs::create_dir_all(staging.path().join("codex").join(rollout_path(OTHER))).unwrap();
    let mut job = test_job(
        Provider::Codex,
        &root,
        vec![entry(Provider::Codex, PARENT, &[rollout_path(PARENT)])],
        &[],
    );
    job.codex_delete = fake_codex;
    let outcome = delete_backed_up(&job, staging.path(), &mut |_, _, _| {}).unwrap();
    assert!(CALLS.with(|calls| calls.borrow().is_empty()));
    assert!(outcome.done.is_empty());
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].reason, CODEX_REST_FAILED);
    for id in [PARENT, CHILD, OTHER] {
        assert!(root.join(rollout_path(id)).is_file());
    }
    // Nothing staged for the refused run is left to clutter the Trash.
    assert!(
        !staging
            .path()
            .join("codex")
            .join(rollout_path(PARENT))
            .exists()
    );
    assert!(
        !staging
            .path()
            .join("codex")
            .join(rollout_path(CHILD))
            .exists()
    );
}

#[test]
fn a_thread_listed_twice_is_asked_for_and_counted_once() {
    CALLS.with(|calls| calls.borrow_mut().clear());
    let (_dir, root) = codex_home();
    let archived = format!("archived_sessions/rollout-2026-11-01T10-00-00-{OTHER}.jsonl");
    write(&root.join(&archived), b"archived");
    let staging = tempfile::tempdir().unwrap();
    let mut job = test_job(
        Provider::Codex,
        &root,
        vec![
            entry(Provider::Codex, OTHER, &[rollout_path(OTHER)]),
            entry(Provider::Codex, OTHER, std::slice::from_ref(&archived)),
        ],
        &[],
    );
    job.codex_delete = |tool, home, ids, progress| {
        let outcome = fake_codex(tool, home, ids, progress);
        let _ = fs::remove_file(home.join(format!(
            "archived_sessions/rollout-2026-11-01T10-00-00-{OTHER}.jsonl"
        )));
        outcome
    };
    let outcome = delete_backed_up(&job, staging.path(), &mut |_, _, _| {}).unwrap();
    assert_eq!(
        CALLS.with(|calls| calls.borrow().clone()),
        [vec![OTHER.to_owned()]]
    );
    assert_eq!(outcome.done.len(), 2);
    let ids: HashSet<&str> = outcome
        .done
        .iter()
        .map(|entry| entry.conversation_id.as_str())
        .collect();
    assert_eq!(ids.len(), 1);
    assert!(outcome.also_removed.is_empty());
}

#[test]
fn rollout_ids_are_read_from_file_names() {
    assert_eq!(rollout_id(&rollout_path(CHILD)).as_deref(), Some(CHILD));
    assert_eq!(
        rollout_id(&format!("{}.zst", rollout_path(CHILD))).as_deref(),
        Some(CHILD)
    );
    assert_eq!(rollout_id("sessions/notes.txt"), None);
}

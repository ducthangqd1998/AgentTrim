//! Restore experiment: can a Claude Code cleanup be undone from its backup folder? Test-only: no
//! Restore button exists. Everything runs on fake data in temporary folders.
//!
//! The procedure under test, `restore`, puts back every file of the backup's `claude/`
//! folder at the same relative path under the source root, after checking that:
//! - the root still looks like a Claude Code root (a `projects` folder);
//! - every path the cleanup removed is in the backup;
//! - no target exists, so nothing is overwritten.
//!
//! A failure part-way removes what it wrote and leaves the backup as it was.

use super::*;
use std::collections::BTreeMap;

/// Every file under `root` with its size and content hash, by relative path.
fn manifest(root: &Path) -> BTreeMap<String, (u64, u64)> {
    let mut out = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(&dir).unwrap().flatten() {
            let path = item.path();
            if item.file_type().unwrap().is_dir() {
                pending.push(path);
                continue;
            }
            let data = fs::read(&path).unwrap();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let hash = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
            });
            out.insert(relative, (data.len() as u64, hash));
        }
    }
    out
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(items) = fs::read_dir(&next) else {
            continue;
        };
        for item in items.flatten() {
            if item.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(item.path());
            } else {
                out.push(item.path());
            }
        }
    }
    out.sort();
    out
}

/// Puts the Claude Code files of `backup` back under `root`. `removed` are the entry paths
/// the cleanup moved, as the snapshot listed them.
fn restore(backup: &Path, root: &Path, removed: &[String]) -> Result<usize, String> {
    if !root.join("projects").is_dir() {
        return Err("The source root changed; nothing was restored.".into());
    }
    let saved = backup.join(folder_name(Provider::Claude));
    if let Some(missing) = removed
        .iter()
        .find(|relative| fs::symlink_metadata(saved.join(relative)).is_err())
    {
        return Err(format!(
            "The backup is missing {missing}; nothing was restored."
        ));
    }
    let files = files_under(&saved);
    let mut plan = Vec::new();
    for file in &files {
        let relative = file.strip_prefix(&saved).map_err(|_| "Unexpected path.")?;
        let target = inside(root, &relative.to_string_lossy())?;
        if fs::symlink_metadata(&target).is_ok() {
            return Err(format!(
                "{} already exists; nothing was restored.",
                relative.display()
            ));
        }
        plan.push((file.clone(), target));
    }
    let mut written: Vec<PathBuf> = Vec::new();
    // Folders this restore created, outermost first, removed again on failure if empty.
    let mut created: Vec<PathBuf> = Vec::new();
    for (source, target) in &plan {
        let mut missing = Vec::new();
        let mut parent = target.parent();
        while let Some(dir) = parent.filter(|dir| !dir.exists()) {
            missing.push(dir.to_path_buf());
            parent = dir.parent();
        }
        created.extend(missing.into_iter().rev());
        let step = target
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::copy(source, target).map(|_| ()));
        if step.is_err() {
            for path in written.iter().rev() {
                let _ = fs::remove_file(path);
            }
            for dir in created.iter().rev() {
                let _ = fs::remove_dir(dir);
            }
            return Err("Restoring stopped part-way; what was written was removed.".into());
        }
        written.push(target.clone());
    }
    Ok(written.len())
}

const ID: &str = "11111111-2222-4333-8444-555555555555";
const OTHER: &str = "11111111-2222-4333-8444-666666666666";

/// A Claude Code root with one session that has a transcript, a subagent, a tool result and
/// file history, plus another session and memory that a cleanup must not touch.
fn layout() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let folder = root.join("projects/-work-atlas");
    let put = |path: PathBuf, data: &[u8]| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    put(
        folder.join(format!("{ID}.jsonl")),
        b"{\"type\":\"user\",\"cwd\":\"/work/atlas\"}\n{\"type\":\"assistant\"}\n",
    );
    put(
        folder.join(ID).join("subagents/agent-a1.jsonl"),
        b"{\"type\":\"user\"}\n",
    );
    put(folder.join(ID).join("tool-results/out.txt"), b"output");
    put(
        root.join("file-history").join(ID).join("a@v1"),
        b"version one",
    );
    put(
        folder.join(format!("{OTHER}.jsonl")),
        b"{\"type\":\"user\",\"cwd\":\"/work/atlas\"}\n",
    );
    put(folder.join("memory/MEMORY.md"), b"notes");
    (dir, root)
}

fn scan(root: &Path) -> Vec<Entry> {
    let source = agenttrim_scanner::Source {
        provider: Provider::Claude,
        root: root.to_owned(),
        exclusions: Vec::new(),
    };
    agenttrim_scanner::scan(
        &[source],
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap()
    .entries
}

/// Runs the real Claude Code cleanup steps on `ID` and returns its entry as scanned.
fn clean(root: &Path, staging: &Path) -> Entry {
    let entry = scan(root)
        .into_iter()
        .find(|entry| entry.conversation_id == ID)
        .unwrap();
    let job = Job {
        provider: Provider::Claude,
        root: root.to_owned(),
        exclusions: Vec::new(),
        entries: vec![entry.clone()],
        skipped: Vec::new(),
        tool: Ok(PathBuf::new()),
        app_data_dir: None,
        scanned_at: i64::MAX / 2,
        codex_delete: |_, _, _, _| unreachable!(),
        pinned: HashSet::new(),
    };
    let outcome = delete_backed_up(&job, staging, &mut |_, _, _| {}).unwrap();
    assert_eq!(outcome.done.len(), 1, "{:?}", outcome.failed);
    entry
}

#[test]
fn a_claude_cleanup_restores_to_the_same_files_and_scans_the_same() {
    let (_dir, root) = layout();
    let staging = tempfile::tempdir().unwrap();
    let before = manifest(&root);
    let entry = clean(&root, staging.path());
    let after_cleanup = manifest(&root);
    // Transcript, subagent, tool result and file history left; the other session and memory
    // stayed.
    assert_eq!(before.len() - after_cleanup.len(), 4);
    assert!(after_cleanup.contains_key(&format!("projects/-work-atlas/{OTHER}.jsonl")));
    assert!(after_cleanup.contains_key("projects/-work-atlas/memory/MEMORY.md"));

    assert_eq!(restore(staging.path(), &root, &entry.paths).unwrap(), 4);
    assert_eq!(manifest(&root), before);
    // AgentTrim's scanner reads the restored session as before: same ID, project, size.
    let again = scan(&root)
        .into_iter()
        .find(|found| found.conversation_id == ID)
        .unwrap();
    assert_eq!(again.project, entry.project);
    assert_eq!(again.bytes, entry.bytes);
    assert_eq!(again.paths, entry.paths);
}

#[test]
fn restoring_never_overwrites_an_existing_file() {
    let (_dir, root) = layout();
    let staging = tempfile::tempdir().unwrap();
    let entry = clean(&root, staging.path());
    // A new transcript with the same ID appeared meanwhile.
    let transcript = root.join(format!("projects/-work-atlas/{ID}.jsonl"));
    fs::write(&transcript, b"newer").unwrap();
    let before = manifest(&root);
    assert!(
        restore(staging.path(), &root, &entry.paths)
            .unwrap_err()
            .contains("already exists")
    );
    assert_eq!(manifest(&root), before);
    assert_eq!(fs::read(&transcript).unwrap(), b"newer");
}

#[test]
fn a_backup_missing_a_path_or_a_changed_root_restores_nothing() {
    let (_dir, root) = layout();
    let staging = tempfile::tempdir().unwrap();
    let entry = clean(&root, staging.path());
    let before = manifest(&root);
    // The user deleted part of the backup.
    let saved = staging.path().join("claude");
    fs::remove_dir_all(saved.join("file-history")).unwrap();
    assert!(
        restore(staging.path(), &root, &entry.paths)
            .unwrap_err()
            .contains("missing")
    );
    assert_eq!(manifest(&root), before);

    let other = tempfile::tempdir().unwrap();
    assert!(
        restore(staging.path(), other.path(), &entry.paths)
            .unwrap_err()
            .contains("root changed")
    );
    assert!(manifest(other.path()).is_empty());
}

#[test]
#[cfg(unix)]
fn a_failure_part_way_removes_what_was_written() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, root) = layout();
    let staging = tempfile::tempdir().unwrap();
    let entry = clean(&root, staging.path());
    let before = manifest(&root);
    let backup = manifest(&staging.path().join("claude"));
    // File history is restored first; then the project folder cannot be written.
    let folder = root.join("projects/-work-atlas");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let result = restore(staging.path(), &root, &entry.paths);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.unwrap_err().contains("part-way"));
    let after = manifest(&root);
    assert_eq!(after, before);
    // The session's file-history folder it had created is gone again.
    assert!(!root.join("file-history").join(ID).exists());
    assert_eq!(manifest(&staging.path().join("claude")), backup);
}

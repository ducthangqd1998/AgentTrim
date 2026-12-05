//! Deleting conversations through each provider's own tooling.
//!
//! AgentTrim never edits provider databases. Codex conversations are deleted with the Codex
//! app server's `thread/delete`, which removes the rollout and its state records together.
//! Antigravity conversations are deleted with `agy conversations clean`, which removes the
//! conversation store and its summary record; AgentTrim then moves the orphaned `brain/<id>/`
//! artifacts aside. Before anything is deleted, every affected file is hard-linked (or copied)
//! into a backup folder that ends up in the Trash, so a deletion can be undone by putting the
//! files back. Both providers rebuild their index from restored files.
//!
//! Claude Code keeps no index: it finds sessions from their files, and removes old ones
//! itself. A Claude Code session is moved, transcript first, into the same backup folder, so
//! putting the files back restores it. Sessions that Claude Code has open are left alone.

use crate::{
    scan::{ScanState, Selection},
    settings::Store,
};
use agenttrim_scanner::{Entry, Provider, decimal_bytes};
use serde::Serialize;
use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const CALL_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    provider: Provider,
    count: usize,
    #[serde(serialize_with = "decimal_bytes")]
    bytes: u64,
    /// The provider tool that performs the deletion, if found.
    tool: Option<String>,
    /// Why the cleanup cannot run now. The UI shows it and disables the action.
    blocker: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub(crate) deleted: usize,
    #[serde(serialize_with = "decimal_bytes")]
    pub(crate) bytes: u64,
    pub(crate) failed: Vec<Failure>,
    /// Where the backup went: the Trash, or a folder that could not be moved there.
    pub(crate) backup: Option<Backup>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    conversation_id: String,
    pub(crate) reason: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Backup {
    Trash { name: String },
    Folder { path: String },
}

/// Everything needed to act on one selection, resolved and checked.
pub(crate) struct Job {
    provider: Provider,
    root: PathBuf,
    entries: Vec<Entry>,
    tool: Result<PathBuf, String>,
    /// For Antigravity: the app data directory name relative to `~/.gemini`.
    app_data_dir: Option<String>,
}

fn prepare(app: &AppHandle, selection: &Selection) -> Result<Job, String> {
    let (revision, entries) = app.state::<ScanState>().select(selection)?;
    prepare_entries(app, selection.provider, revision, entries)
}

/// Resolves and checks a cleanup of `entries`, all from `provider`, scanned at `revision`.
pub(crate) fn prepare_entries(
    app: &AppHandle,
    provider: Provider,
    revision: u64,
    entries: Vec<Entry>,
) -> Result<Job, String> {
    if entries.is_empty() {
        return Err("No conversations are selected.".into());
    }
    let (current, sources) = app.state::<Store>().sources()?;
    if current != revision {
        return Err("Sources changed since this scan. Scan again before deleting.".into());
    }
    let root = sources
        .into_iter()
        .find(|source| source.provider == provider)
        .map(|source| source.root)
        .ok_or("This source is no longer enabled. Scan again before deleting.")?;
    if let Some(entry) = entries
        .iter()
        .find(|entry| !is_uuid(&entry.conversation_id))
    {
        return Err(format!(
            "Conversation {} has an unexpected ID and cannot be deleted.",
            entry.conversation_id
        ));
    }
    let home = app.path().home_dir().map_err(|error| error.to_string())?;
    let (tool, app_data_dir) = match provider {
        Provider::Codex => (find_codex(&home), None),
        // AgentTrim moves Claude Code sessions itself; no provider tool is involved.
        Provider::Claude => (Ok(PathBuf::new()), None),
        Provider::Antigravity => {
            let relative = root
                .strip_prefix(home.join(".gemini"))
                .ok()
                .and_then(|path| path.to_str())
                .filter(|path| !path.is_empty())
                .map(str::to_owned);
            (find_agy(&home), relative)
        }
    };
    Ok(Job {
        provider,
        root,
        entries,
        tool,
        app_data_dir,
    })
}

pub(crate) fn blocker(job: &Job) -> Option<String> {
    if let Err(message) = &job.tool {
        return Some(message.clone());
    }
    match job.provider {
        Provider::Codex if codex_server_running() => Some(
            "Codex is running. Quit ChatGPT, the Codex app, and any Codex CLI session, then try again."
                .into(),
        ),
        Provider::Antigravity if job.app_data_dir.is_none() => Some(
            "Cleanup supports Antigravity data stored under ~/.gemini only.".into(),
        ),
        _ => None,
    }
}

#[tauri::command]
pub async fn plan_cleanup(app: AppHandle, selection: Selection) -> Result<Plan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let job = prepare(&app, &selection)?;
        Ok(Plan {
            provider: job.provider,
            count: job.entries.len(),
            bytes: job.entries.iter().map(|entry| entry.bytes).sum(),
            tool: job
                .tool
                .as_ref()
                .ok()
                .filter(|path| !path.as_os_str().is_empty())
                .map(|path| path.display().to_string()),
            blocker: blocker(&job),
        })
    })
    .await
    .map_err(|_| "Could not prepare the cleanup.".to_owned())?
}

#[tauri::command]
pub async fn run_cleanup(app: AppHandle, selection: Selection) -> Result<Report, String> {
    tauri::async_runtime::spawn_blocking(move || run_job(&app, &prepare(&app, &selection)?))
        .await
        .map_err(|_| "The cleanup stopped unexpectedly.".to_owned())?
}

/// Runs a prepared cleanup. No scan runs meanwhile.
pub(crate) fn run_job(app: &AppHandle, job: &Job) -> Result<Report, String> {
    if let Some(message) = blocker(job) {
        return Err(message);
    }
    let state = app.state::<ScanState>();
    state.begin_cleanup()?;
    let staging = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())
        .and_then(|dir| backup_folder(&dir));
    let result = staging.and_then(|staging| execute(job, &staging));
    state.end_cleanup();
    result
}

fn backup_folder(data_dir: &Path) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let path = data_dir.join(format!("AgentTrim backup {stamp}"));
    fs::create_dir_all(&path)
        .map_err(|error| format!("Could not create a backup folder: {error}"))?;
    Ok(path)
}

fn execute(job: &Job, staging: &Path) -> Result<Report, String> {
    let tool = job.tool.as_ref().map_err(Clone::clone)?;
    let mut failed = Vec::new();
    let mut done = Vec::new();
    // Conversations the provider still has. Their staged copies are dropped at the end.
    let mut kept = HashSet::new();

    // 1. Back up every file the provider is about to delete.
    let mut ready = Vec::new();
    for entry in &job.entries {
        match back_up(&job.root, staging, entry, job.provider) {
            Ok(()) => ready.push(entry),
            Err(reason) => {
                kept.insert(entry.conversation_id.as_str());
                failed.push(Failure {
                    conversation_id: entry.conversation_id.clone(),
                    reason,
                });
            }
        }
    }

    // 2. Delete through the provider, then confirm the files are gone.
    match job.provider {
        Provider::Codex => {
            let ids: Vec<&str> = ready
                .iter()
                .map(|entry| entry.conversation_id.as_str())
                .collect();
            let outcomes = codex_delete(tool, &job.root, &ids);
            for (entry, outcome) in ready.into_iter().zip(outcomes) {
                match outcome
                    .and_then(|()| gone(&job.root, entry, &["sessions", "archived_sessions"]))
                {
                    Ok(()) => done.push(entry),
                    Err(reason) => {
                        kept.insert(entry.conversation_id.as_str());
                        failed.push(Failure {
                            conversation_id: entry.conversation_id.clone(),
                            reason,
                        });
                    }
                }
            }
        }
        Provider::Claude => {
            let open = claude_open_sessions(&job.root);
            for entry in ready {
                let outcome = if open.contains(&entry.conversation_id) {
                    Err("This session is open in Claude Code. Close it and try again.".to_owned())
                } else {
                    move_aside(&job.root, staging, entry, job.provider, |_| true)
                };
                match outcome {
                    Ok(()) => done.push(entry),
                    Err(reason) => failed.push(Failure {
                        conversation_id: entry.conversation_id.clone(),
                        reason,
                    }),
                }
            }
        }
        Provider::Antigravity => {
            let app_data_dir = job.app_data_dir.as_deref().unwrap_or_default();
            for entry in ready {
                let stored = entry
                    .paths
                    .iter()
                    .any(|path| in_scope(path, "conversations"));
                let deleted = if stored {
                    agy_clean(tool, app_data_dir, &entry.conversation_id)
                        .and_then(|()| gone(&job.root, entry, &["conversations"]))
                } else {
                    // Artifacts without a stored conversation are unknown to Antigravity.
                    Ok(())
                };
                let outcome = match deleted {
                    Err(reason) => {
                        kept.insert(entry.conversation_id.as_str());
                        Err(reason)
                    }
                    Ok(()) => move_aside(&job.root, staging, entry, job.provider, |path| {
                        in_scope(path, "brain")
                    })
                    .map_err(|reason| {
                        format!("The conversation was deleted, but its artifacts stayed: {reason}")
                    }),
                };
                match outcome {
                    Ok(()) => done.push(entry),
                    Err(reason) => failed.push(Failure {
                        conversation_id: entry.conversation_id.clone(),
                        reason,
                    }),
                }
            }
        }
    }

    // 3. Keep backups only for conversations that were deleted: a kept conversation is still
    // in place, and its staged copy would only clutter the Trash. Moved files are never staged
    // copies, so they are not removed here.
    for entry in job
        .entries
        .iter()
        .filter(|entry| kept.contains(entry.conversation_id.as_str()))
    {
        for relative in &entry.paths {
            if moved(job.provider, relative) {
                continue;
            }
            let _ = fs::remove_file(staging.join(folder_name(job.provider)).join(relative));
        }
    }

    // 4. Hand the backup to the Trash. If that fails, the folder stays where it is.
    let has_backup = has_files(staging);
    let backup = if !has_backup {
        let _ = fs::remove_dir_all(staging);
        None
    } else {
        let name = staging
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(match trash::delete(staging) {
            Ok(()) => Backup::Trash { name },
            Err(_) => Backup::Folder {
                path: staging.display().to_string(),
            },
        })
    };
    Ok(Report {
        deleted: done.len(),
        bytes: done.iter().map(|entry| entry.bytes).sum(),
        failed,
        backup,
    })
}

fn has_files(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|items| {
        items.flatten().any(|item| {
            item.file_type().is_ok_and(|kind| {
                if kind.is_dir() {
                    has_files(&item.path())
                } else {
                    true
                }
            })
        })
    })
}

/// A path from the snapshot, checked to stay inside the source root.
fn inside(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = Path::new(relative);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("The storage path is not inside the source folder.".into());
    }
    Ok(root.join(relative))
}

/// Whether a path is under a top-level folder. Snapshot paths use the platform separator.
fn in_scope(relative: &str, scope: &str) -> bool {
    Path::new(relative).starts_with(scope)
}

/// Paths that AgentTrim moves into the backup folder itself instead of copying first:
/// Antigravity `brain/` folders, and every Claude Code path.
fn moved(provider: Provider, relative: &str) -> bool {
    match provider {
        Provider::Codex => false,
        Provider::Antigravity => in_scope(relative, "brain"),
        Provider::Claude => true,
    }
}

/// Hard-links (or copies) the files a provider will delete into the backup folder, keeping
/// their path relative to the source root. Moved paths are handled later, by `move_aside`.
fn back_up(root: &Path, staging: &Path, entry: &Entry, provider: Provider) -> Result<(), String> {
    for relative in &entry.paths {
        if moved(provider, relative) {
            continue;
        }
        let source = inside(root, relative)?;
        let meta = fs::symlink_metadata(&source)
            .map_err(|_| "A file changed since the scan. Scan again.".to_owned())?;
        if !meta.file_type().is_file() {
            return Err("A file changed since the scan. Scan again.".into());
        }
        let target = staging.join(folder_name(provider)).join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("Backup failed: {error}"))?;
        }
        if fs::hard_link(&source, &target).is_err() {
            fs::copy(&source, &target).map_err(|error| format!("Backup failed: {error}"))?;
        }
    }
    Ok(())
}

fn folder_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Codex => "codex",
        Provider::Antigravity => "antigravity",
        Provider::Claude => "claude",
    }
}

/// Confirms that the provider removed the entry's files under the given top-level folders.
fn gone(root: &Path, entry: &Entry, scopes: &[&str]) -> Result<(), String> {
    for relative in &entry.paths {
        if !scopes.iter().any(|scope| in_scope(relative, scope)) {
            continue;
        }
        if fs::symlink_metadata(inside(root, relative)?).is_ok() {
            return Err(
                "The provider kept this conversation. It may be open; close it and try again."
                    .into(),
            );
        }
    }
    Ok(())
}

/// Moves the entry's paths that `select` picks into the backup folder, in snapshot order with
/// files first: for Claude Code, the transcript goes before the folders that belong to it, so
/// a partial move never leaves a transcript without its subagents. A path already gone is
/// skipped. A path on another volume goes to the Trash directly.
fn move_aside(
    root: &Path,
    staging: &Path,
    entry: &Entry,
    provider: Provider,
    select: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let mut paths = Vec::new();
    for relative in entry.paths.iter().filter(|path| select(path)) {
        let source = inside(root, relative)?;
        match fs::symlink_metadata(&source) {
            Ok(meta) if meta.is_file() => paths.insert(0, (relative, source)),
            Ok(meta) if meta.is_dir() => paths.push((relative, source)),
            Ok(_) => return Err("Files changed since the scan. Scan again.".into()),
            Err(_) => {}
        }
    }
    for (relative, source) in paths {
        let target = staging.join(folder_name(provider)).join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("Backup failed: {error}"))?;
        }
        if fs::rename(&source, &target).is_err() {
            trash::delete(&source)
                .map_err(|error| format!("Could not move files to the Trash: {error}"))?;
        }
    }
    Ok(())
}

// ---- Claude Code ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeSession {
    pid: u32,
    session_id: String,
}

/// Session IDs that a running Claude Code process has registered in `sessions/<pid>.json`.
/// A stale record whose process has exited does not count; a reused PID errs on the safe side.
fn claude_open_sessions(root: &Path) -> HashSet<String> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let records: Vec<ClaudeSession> = fs::read_dir(root.join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|item| item.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|item| fs::read(item.path()).ok())
        .filter(|data| data.len() <= 64 * 1024)
        .filter_map(|data| serde_json::from_slice(&data).ok())
        .collect();
    if records.is_empty() {
        return HashSet::new();
    }
    let Ok(mut system) = System::new() else {
        // Without a process list every registered session counts as open.
        return records
            .into_iter()
            .map(|record| record.session_id)
            .collect();
    };
    let pids: Vec<Pid> = records
        .iter()
        .map(|record| Pid::from_u32(record.pid))
        .collect();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    records
        .into_iter()
        .filter(|record| system.process(Pid::from_u32(record.pid)).is_some())
        .map(|record| record.session_id)
        .collect()
}

// ---- Codex ---------------------------------------------------------------------------------

/// Deletes threads with the Codex app server, one `thread/delete` request each.
fn codex_delete(codex: &Path, codex_home: &Path, ids: &[&str]) -> Vec<Result<(), String>> {
    if ids.is_empty() {
        return Vec::new();
    }
    let failure = |message: String| ids.iter().map(|_| Err(message.clone())).collect();
    let mut command = Command::new(codex);
    command
        .arg("app-server")
        .env("CODEX_HOME", codex_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_window(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failure(format!("Could not start Codex: {error}")),
    };
    let mut server = Server::new(&mut child);
    let outcome = (|| {
        server.call(
            "initialize",
            serde_json::json!({
                "clientInfo": { "name": "agenttrim", "title": "AgentTrim", "version": env!("CARGO_PKG_VERSION") }
            }),
        )?;
        server.notify("initialized")?;
        Ok::<_, String>(
            ids.iter()
                .map(|id| {
                    server
                        .call("thread/delete", serde_json::json!({ "threadId": id }))
                        .map(|_| ())
                })
                .collect::<Vec<_>>(),
        )
    })();
    drop(server);
    let _ = child.kill();
    let _ = child.wait();
    outcome.unwrap_or_else(failure)
}

/// A minimal JSON-RPC client over the app server's stdio, one JSON object per line.
struct Server<'a> {
    stdin: Option<std::process::ChildStdin>,
    lines: mpsc::Receiver<String>,
    next: u64,
    _child: std::marker::PhantomData<&'a mut Child>,
}

impl<'a> Server<'a> {
    fn new(child: &'a mut Child) -> Self {
        let (send, lines) = mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if send.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        Self {
            stdin: child.stdin.take(),
            lines,
            next: 0,
            _child: std::marker::PhantomData,
        }
    }

    fn write(&mut self, message: serde_json::Value) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("Codex closed its input.")?;
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .map_err(|_| "Codex stopped responding.".to_owned())
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.write(serde_json::json!({ "method": method }))
    }

    fn call(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.next += 1;
        let id = self.next;
        self.write(serde_json::json!({ "id": id, "method": method, "params": params }))?;
        loop {
            let line = self
                .lines
                .recv_timeout(CALL_TIMEOUT)
                .map_err(|_| "Codex did not answer in time.".to_owned())?;
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if message.get("id").and_then(serde_json::Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let text = error
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("unknown error");
                return Err(format!("Codex refused: {text}"));
            }
            return Ok(message.get("result").cloned().unwrap_or_default());
        }
    }
}

/// Whether a Codex app server is running. A second server on the same home could race it.
fn codex_server_running() -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    // If the process list is unavailable, the provider's own locks remain the safeguard.
    let Ok(mut system) = System::new() else {
        return false;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_exe(UpdateKind::Always),
    );
    system.processes().values().any(|process| {
        let name = process.name().to_string_lossy().to_ascii_lowercase();
        (name == "codex" || name == "codex.exe")
            && process.cmd().iter().any(|arg| arg == "app-server")
    })
}

fn find_codex(home: &Path) -> Result<PathBuf, String> {
    let mut candidates = vec![
        PathBuf::from("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
        PathBuf::from("/Applications/Codex.app/Contents/Resources/codex"),
        home.join("Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
    ];
    candidates.extend(
        common_bins(home)
            .into_iter()
            .map(|dir| dir.join(exe("codex"))),
    );
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| "Codex was not found. Install the Codex CLI or the ChatGPT app.".into())
}

// ---- Antigravity ---------------------------------------------------------------------------

fn agy_clean(agy: &Path, app_data_dir: &str, id: &str) -> Result<(), String> {
    let mut command = Command::new(agy);
    command
        .arg(format!("--app_data_dir={app_data_dir}"))
        .args(["conversations", "clean", "--yes", id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    hide_window(&mut command);
    let child = command
        .spawn()
        .map_err(|error| format!("Could not start Antigravity: {error}"))?;
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let _ = send.send(child.wait_with_output());
    });
    let output = receive
        .recv_timeout(CALL_TIMEOUT)
        .map_err(|_| "Antigravity did not answer in time.".to_owned())?
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let text = String::from_utf8_lossy(&output.stderr);
        let line = text
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("unknown error");
        Err(format!("Antigravity refused: {}", line.trim()))
    }
}

fn find_agy(home: &Path) -> Result<PathBuf, String> {
    let mut candidates = vec![home.join(".gemini/bin").join(exe("agy"))];
    candidates.extend(
        common_bins(home)
            .into_iter()
            .map(|dir| dir.join(exe("agy"))),
    );
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            "The Antigravity CLI (agy) was not found. Install it from Antigravity, then try again."
                .into()
        })
}

// ---- Shared --------------------------------------------------------------------------------

/// PATH, plus the usual install folders: apps launched from Finder get a minimal PATH.
fn common_bins(home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    dirs.extend([
        home.join(".local/bin"),
        home.join(".cargo/bin"),
        home.join(".npm-global/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    let mut seen = HashSet::new();
    dirs.retain(|dir| dir.is_absolute() && seen.insert(dir.clone()));
    dirs
}

fn exe(name: &str) -> OsString {
    let mut name = OsString::from(name);
    if cfg!(windows) {
        name.push(".exe");
    }
    name
}

fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

#[cfg(test)]
mod tests {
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
        let outcome = codex_delete(&codex, home.path(), &[id]);
        assert!(matches!(outcome.as_slice(), [Ok(())]), "{outcome:?}");
        gone(home.path(), &entry, &["sessions"]).unwrap();
        assert!(staging.path().join("codex").join(&relative).is_file());
        // An unknown thread is refused, not silently ignored.
        let missing = codex_delete(
            &codex,
            home.path(),
            &["019aa000-1111-7222-8333-000000000000"],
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
        let outcome = codex_delete(&codex, home.path(), &ids);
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
        let staging = tempfile::tempdir().unwrap();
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
}

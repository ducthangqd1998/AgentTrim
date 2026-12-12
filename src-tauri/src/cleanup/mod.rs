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

use crate::error::{
    AppError, CODEX_RUNNING, PINS_UNCONFIRMED, READ_ONLY, SOURCE_DISABLED, SOURCES_CHANGED,
};
use crate::{
    cleanup_plan::{Context, Plans, Stored},
    history::{History, Trigger},
    scan::{CleanupGuard, ScanInfo, ScanState, Selection},
    settings::Store,
};
use agenttrim_scanner::{Entry, Provider, decimal_bytes};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};

mod antigravity;
mod backup;
mod claude;
mod codex;
#[cfg(test)]
mod restore_experiment;
#[cfg(test)]
mod tests;
mod validation;

use antigravity::*;
use backup::*;
use claude::*;
use codex::*;
use validation::*;
pub(crate) use validation::{is_uuid as deletable_id, protected_path};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupProgress {
    done: usize,
    total: usize,
    current_id: String,
}

const CALL_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Confirms exactly this list with `run_cleanup`. `None` when there is nothing to run.
    plan_id: Option<u64>,
    provider: Provider,
    count: usize,
    #[serde(serialize_with = "decimal_bytes")]
    bytes: u64,
    /// Selected conversations left out because deleting them would touch an excluded path.
    excluded: usize,
    #[serde(serialize_with = "decimal_bytes")]
    excluded_bytes: u64,
    /// Selected conversations the user pinned. Confirming them takes a separate consent,
    /// which `run_cleanup` checks.
    pinned: usize,
    /// The provider tool that performs the deletion, if found.
    tool: Option<String>,
    /// Why the cleanup cannot run now. The UI shows it and disables the action.
    blocker: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub(crate) deleted: usize,
    #[serde(serialize_with = "decimal_bytes")]
    pub(crate) bytes: u64,
    pub(crate) failed: Vec<Failure>,
    /// Conversations left alone on purpose before anything was written, such as ones that
    /// hold an excluded path.
    pub(crate) skipped: Vec<Failure>,
    /// Other conversations the provider removed along with the selected ones, such as Codex
    /// subagent threads. Their files are in the backup.
    pub(crate) also_removed: Vec<String>,
    /// Pinned Codex threads the provider removed along with the selection and AgentTrim put
    /// back from the backup.
    pub(crate) restored: Vec<String>,
    /// Where the backup went: the Trash, or a folder that could not be moved there.
    pub(crate) backup: Option<Backup>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub(crate) conversation_id: String,
    pub(crate) reason: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Backup {
    Trash { name: String },
    Folder { path: String },
}

/// Everything needed to act on one selection, resolved and checked.
pub(crate) struct Job {
    provider: Provider,
    root: PathBuf,
    /// The source's exclusions, relative to `root`. Nothing under them is ever moved.
    exclusions: Vec<PathBuf>,
    entries: Vec<Entry>,
    /// Entries taken out of the selection before anything runs, with the reason.
    skipped: Vec<(Entry, String)>,
    tool: Result<PathBuf, String>,
    /// For Antigravity: the app data directory name relative to `~/.gemini`.
    app_data_dir: Option<String>,
    /// When the scan that found the entries started, in seconds since the epoch. A file
    /// changed later may be in use again, so its conversation is left alone.
    scanned_at: i64,
    codex_delete: CodexDelete,
    /// Pinned conversation IDs of the source. A pinned Codex thread that the provider removes
    /// along with a selected one is put back from the backup.
    pinned: HashSet<String>,
}

impl Job {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn skipped(&self) -> impl Iterator<Item = &Entry> {
        self.skipped.iter().map(|(entry, _)| entry)
    }
}

/// Resolves and checks a cleanup of `entries`, all from `provider`, found by `scan`.
/// Entries that hold an excluded path are taken out of the job, never acted on.
pub(crate) fn prepare_entries(
    app: &AppHandle,
    provider: Provider,
    scan: ScanInfo,
    entries: Vec<Entry>,
) -> Result<Job, String> {
    let ScanInfo {
        revision,
        started_at: scanned_at,
    } = scan;
    // Every cleanup, manual, reviewed or scheduled, is prepared here.
    if !provider.can_clean() {
        return Err(READ_ONLY.into());
    }
    if entries.is_empty() {
        return Err("No conversations are selected.".into());
    }
    let (current, sources) = app.state::<Store>().sources()?;
    if current != revision {
        return Err(SOURCES_CHANGED.into());
    }
    let source = sources
        .into_iter()
        .find(|source| source.provider == provider)
        .ok_or(SOURCE_DISABLED)?;
    if let Some(entry) = entries
        .iter()
        .find(|entry| !is_uuid(&entry.conversation_id))
    {
        return Err(format!(
            "Conversation {} has an unexpected ID and cannot be deleted.",
            entry.conversation_id
        ));
    }
    let root = source.root;
    let (entries, skipped) = split_protected(entries, &source.exclusions);
    let home = app.path().home_dir().map_err(|error| error.to_string())?;
    let (tool, app_data_dir) = match provider {
        Provider::Codex => (find_codex(&home), None),
        // AgentTrim moves Claude Code sessions itself; no provider tool is involved.
        Provider::Claude => (Ok(PathBuf::new()), None),
        Provider::Gemini => (Err(READ_ONLY.to_owned()), None),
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
        exclusions: source.exclusions,
        entries,
        skipped,
        tool,
        app_data_dir,
        scanned_at,
        codex_delete,
        pinned: app.state::<Store>().pinned(provider)?,
    })
}

/// Splits entries into the ones a cleanup may act on and the ones an exclusion protects.
fn split_protected(
    entries: Vec<Entry>,
    exclusions: &[PathBuf],
) -> (Vec<Entry>, Vec<(Entry, String)>) {
    let mut allowed = Vec::with_capacity(entries.len());
    let mut skipped = Vec::new();
    for entry in entries {
        match protected_path(&entry, exclusions).map(excluded_reason) {
            Some(reason) => skipped.push((entry, reason)),
            None => allowed.push(entry),
        }
    }
    (allowed, skipped)
}

pub(crate) fn blocker(job: &Job) -> Option<String> {
    if job.entries.is_empty() {
        return Some(if job.skipped.is_empty() {
            "No conversations are selected.".into()
        } else {
            "Every selected conversation contains an excluded path, so nothing will be deleted."
                .into()
        });
    }
    if let Err(message) = &job.tool {
        return Some(message.clone());
    }
    match job.provider {
        Provider::Codex if codex_server_running() => Some(CODEX_RUNNING.into()),
        Provider::Antigravity if job.app_data_dir.is_none() => {
            Some("Cleanup supports Antigravity data stored under ~/.gemini only.".into())
        }
        _ => None,
    }
}

/// The current snapshot, sources and rules, as a plan made now would depend on them.
pub(crate) fn context(app: &AppHandle, rules: bool) -> Result<(Context, ScanInfo), String> {
    let (scan_id, scan) = app.state::<ScanState>().current()?;
    let (scope_revision, rules_revision) = app.state::<Store>().revisions()?;
    Ok((
        Context {
            scan_id,
            scope_revision,
            rules_revision: rules.then_some(rules_revision),
        },
        scan,
    ))
}

#[tauri::command]
pub async fn plan_cleanup(app: AppHandle, selection: Selection) -> Result<Plan, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (scan, entries) = app.state::<ScanState>().select(&selection)?;
        let (scope_revision, _) = app.state::<Store>().revisions()?;
        let job = prepare_entries(&app, selection.provider, scan, entries)?;
        let blocker = blocker(&job);
        let plan_id = if job.entries.is_empty() {
            None
        } else {
            Some(app.state::<Plans>().insert(Stored {
                context: Context {
                    scan_id: selection.scan_id,
                    scope_revision,
                    rules_revision: None,
                },
                scan,
                provider: selection.provider,
                project: selection.project.clone(),
                entries: job.entries.clone(),
            })?)
        };
        Ok(Plan {
            plan_id,
            provider: job.provider,
            count: job.entries.len(),
            bytes: total_bytes(&job.entries),
            excluded: job.skipped.len(),
            excluded_bytes: total_bytes(job.skipped()),
            pinned: pinned_count(&job.entries, &job.pinned),
            tool: job
                .tool
                .as_ref()
                .ok()
                .filter(|path| !path.as_os_str().is_empty())
                .map(|path| path.display().to_string()),
            blocker,
        })
    })
    .await
    .map_err(|_| AppError::from("Could not prepare the cleanup."))?
    .map_err(|error: String| AppError::from(error))
}

/// How many conversations of `entries` are pinned, each ID once.
fn pinned_count(entries: &[Entry], pinned: &HashSet<String>) -> usize {
    entries
        .iter()
        .map(|entry| entry.conversation_id.as_str())
        .filter(|id| pinned.contains(*id))
        .collect::<HashSet<_>>()
        .len()
}

pub(crate) fn total_bytes<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> u64 {
    entries
        .into_iter()
        .fold(0u64, |sum, entry| sum.saturating_add(entry.bytes))
}

/// Deletes the conversations of a reviewed manual selection, and nothing else.
#[tauri::command]
pub async fn run_cleanup(
    app: AppHandle,
    plan_id: u64,
    confirm_pinned: Option<bool>,
) -> Result<Report, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ScanState>();
        let guard = state.inner().begin_cleanup()?;
        let (current, _) = context(&app, false)?;
        let plan = app.state::<Plans>().take(plan_id, current)?;
        let job = prepare_entries(&app, plan.provider, plan.scan, plan.entries)?;
        // Pins cannot change between review and here: changing one drops every plan.
        if pinned_count(&job.entries, &job.pinned) > 0 && confirm_pinned != Some(true) {
            return Err(PINS_UNCONFIRMED.to_owned());
        }
        run_job(&app, &job, &guard, Trigger::Manual)
    })
    .await
    .map_err(|_| AppError::from("The cleanup stopped unexpectedly."))?
    .map_err(|error: String| AppError::from(error))
}

/// Runs a prepared cleanup. The guard proves that no scan or other cleanup runs meanwhile.
/// Every kind of cleanup ends here, so this is where a finished job is logged.
pub(crate) fn run_job(
    app: &AppHandle,
    job: &Job,
    _guard: &CleanupGuard,
    trigger: Trigger,
) -> Result<Report, String> {
    if let Some(message) = blocker(job) {
        return Err(message);
    }
    let staging = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())
        .and_then(|dir| backup_folder(&dir))?;
    let report = execute_with(job, &staging, &mut |done, total, current_id| {
        let _ = app.emit(
            "cleanup:progress",
            CleanupProgress {
                done,
                total,
                current_id: current_id.to_owned(),
            },
        );
    })?;
    // The log is a convenience: a failed write never hides what the cleanup did.
    let _ = app
        .state::<History>()
        .record_run(now_seconds(), trigger, job.provider, &report);
    Ok(report)
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

fn execute_with(
    job: &Job,
    staging: &Path,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<Report, String> {
    let Outcome {
        done,
        failed,
        skipped,
        also_removed,
        restored,
    } = delete_backed_up(job, staging, on_progress)?;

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
    // A conversation ID can name more than one entry, such as a Codex thread in both
    // `sessions/` and `archived_sessions/`; it counts once.
    let deleted: HashSet<&str> = done
        .iter()
        .map(|entry| entry.conversation_id.as_str())
        .collect();
    Ok(Report {
        deleted: deleted.len(),
        bytes: total_bytes(done.iter().copied()),
        failed,
        skipped,
        also_removed,
        restored,
        backup,
    })
}

/// What steps 1 to 3 of a cleanup did.
struct Outcome<'a> {
    /// Entries deleted, each with a backup.
    done: Vec<&'a Entry>,
    failed: Vec<Failure>,
    /// Entries left alone on purpose before anything was written.
    skipped: Vec<Failure>,
    /// IDs of other conversations the provider removed too, backed up beforehand.
    also_removed: Vec<String>,
    /// Pinned threads among those, put back.
    restored: Vec<String>,
}

/// Steps 1 to 3 of a cleanup: the entries deleted, with a backup of each in `staging`, and
/// the ones that were not.
fn delete_backed_up<'a>(
    job: &'a Job,
    staging: &Path,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<Outcome<'a>, String> {
    let tool = job.tool.as_ref().map_err(Clone::clone)?;
    let mut failed = Vec::new();
    let mut done = Vec::new();
    let mut also_removed = Vec::new();
    let mut restored = Vec::new();
    let mut skipped: Vec<Failure> = job
        .skipped
        .iter()
        .map(|(entry, reason)| Failure {
            conversation_id: entry.conversation_id.clone(),
            reason: reason.clone(),
        })
        .collect();
    // Entries the provider may still have, by index: a conversation ID can name more than one
    // entry, such as a Codex thread in both `sessions/` and `archived_sessions/`.
    let mut kept = HashSet::new();
    let mut fail = |index: usize, reason: String, kept: &mut HashSet<usize>| {
        kept.insert(index);
        failed.push(Failure {
            conversation_id: job.entries[index].conversation_id.clone(),
            reason,
        });
    };

    // 1. Leave out anything that would reach an excluded path, check that each entry is as
    // the scan saw it, then back up every file the provider is about to delete.
    let mut ready = Vec::new();
    for (index, entry) in job.entries.iter().enumerate() {
        if let Some(path) = protected_path(entry, &job.exclusions) {
            skipped.push(Failure {
                conversation_id: entry.conversation_id.clone(),
                reason: excluded_reason(path),
            });
            continue;
        }
        match unchanged(&job.root, entry, job.scanned_at)
            .and_then(|()| back_up(&job.root, staging, entry, job.provider))
        {
            Ok(()) => ready.push(index),
            Err(reason) => fail(index, reason, &mut kept),
        }
    }

    // 2. Delete through the provider, then confirm the files are gone.
    match job.provider {
        // Never reached: preparing a job refuses a read-only provider. Kept as a refusal.
        Provider::Gemini => {
            for index in ready.drain(..) {
                fail(index, READ_ONLY.to_owned(), &mut kept);
            }
        }
        Provider::Codex => {
            // Deleting a thread also deletes its subagent threads, which need not be in the
            // selection. Every other rollout is backed up first, so whatever Codex removes
            // along with the selection can be put back; if that backup fails, nothing is
            // deleted.
            let selected: HashSet<&str> = ready
                .iter()
                .flat_map(|index| job.entries[*index].paths.iter().map(String::as_str))
                .collect();
            let rest = if ready.is_empty() {
                Ok(Vec::new())
            } else {
                back_up_codex_rest(&job.root, staging, &selected)
            };
            match rest {
                Err(reason) => {
                    for index in ready.drain(..) {
                        fail(index, reason.clone(), &mut kept);
                    }
                }
                Ok(rest) => {
                    // Each thread is asked for once, even when two entries share its ID.
                    let mut ids: Vec<&str> = Vec::new();
                    for index in &ready {
                        let id = job.entries[*index].conversation_id.as_str();
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                    let outcomes = (job.codex_delete)(tool, &job.root, &ids, on_progress);
                    let by_id: HashMap<&str, &Result<(), String>> =
                        ids.iter().copied().zip(outcomes.iter()).collect();
                    let scopes = ["sessions", "archived_sessions"];
                    for index in ready.drain(..) {
                        let entry = &job.entries[index];
                        let unanswered = Err("Codex did not answer.".to_owned());
                        let outcome = by_id
                            .get(entry.conversation_id.as_str())
                            .copied()
                            .unwrap_or(&unanswered);
                        // A thread already deleted with its parent is refused ("no rollout
                        // found"). What matters is that the files are gone; the backup
                        // still holds them.
                        let outcome = match outcome {
                            Ok(()) => gone(&job.root, entry, &scopes),
                            Err(reason) => {
                                gone(&job.root, entry, &scopes).map_err(|_| reason.clone())
                            }
                        };
                        match outcome {
                            Ok(()) => done.push(entry),
                            Err(reason) => fail(index, reason, &mut kept),
                        }
                    }
                    let removed = settle_codex_rest(&job.root, staging, &rest);
                    let (pinned, others): (Vec<String>, Vec<String>) =
                        removed.into_iter().partition(|id| job.pinned.contains(id));
                    also_removed = others;
                    for id in pinned {
                        match put_back_codex(&job.root, staging, &rest, &id) {
                            Ok(()) => restored.push(id),
                            // Still in the backup; the report says so.
                            Err(_) => also_removed.push(id),
                        }
                    }
                }
            }
        }
        Provider::Claude => {
            let open = claude_open_sessions(&job.root);
            let total = ready.len();
            for (step, index) in ready.into_iter().enumerate() {
                let entry = &job.entries[index];
                let outcome = if open.contains(&entry.conversation_id) {
                    Err("This session is open in Claude Code. Close it and try again.".to_owned())
                } else {
                    move_aside(&job.root, staging, entry, job.provider, |_| true)
                };
                match outcome {
                    Ok(()) => done.push(entry),
                    Err(reason) => fail(index, reason, &mut kept),
                }
                on_progress(step + 1, total, &entry.conversation_id);
            }
        }
        Provider::Antigravity => {
            let app_data_dir = job.app_data_dir.as_deref().unwrap_or_default();
            let total = ready.len();
            for (step, index) in ready.into_iter().enumerate() {
                let entry = &job.entries[index];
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
                let outcome = deleted.and_then(|()| {
                    move_aside(&job.root, staging, entry, job.provider, |path| {
                        in_scope(path, "brain")
                    })
                    .map_err(|reason| {
                        format!("The conversation was deleted, but its artifacts stayed: {reason}")
                    })
                });
                match outcome {
                    Ok(()) => done.push(entry),
                    Err(reason) => fail(index, reason, &mut kept),
                }
                on_progress(step + 1, total, &entry.conversation_id);
            }
        }
    }

    // 3. Drop the staged copy of a file only while the original is still in place: then the
    // copy would only clutter the Trash. A provider can fail after deleting some or all of a
    // conversation's files (a timeout, or a sidecar it left behind), and those copies are the
    // only backup. Moved files are never staged copies, so they are not removed here.
    for index in kept {
        let entry = &job.entries[index];
        for relative in &entry.paths {
            if moved(job.provider, relative) {
                continue;
            }
            let still_there =
                inside(&job.root, relative).is_ok_and(|path| fs::symlink_metadata(path).is_ok());
            if still_there {
                let _ = fs::remove_file(staging.join(folder_name(job.provider)).join(relative));
            }
        }
    }

    Ok(Outcome {
        done,
        failed,
        skipped,
        also_removed,
        restored,
    })
}

/// Waits for a child process. After `timeout` it is stopped, so it cannot go on changing
/// provider storage once the cleanup has moved on.
fn wait_or_kill(
    child: &mut Child,
    timeout: Duration,
) -> Result<std::process::ExitStatus, &'static str> {
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("did not finish in time and was stopped.");
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("could not be monitored and was stopped.");
            }
        }
    }
}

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

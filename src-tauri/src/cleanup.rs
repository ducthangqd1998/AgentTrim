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
    cleanup_plan::{Context, Plans, Stored},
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

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupProgress {
    done: usize,
    total: usize,
    current_id: String,
}

const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// `thread/delete` requests written to the Codex app server before reading their answers.
/// Pipelining hides the per-request round trip; a small window keeps a hung server cheap.
const CODEX_BATCH: usize = 16;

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
    /// Conversations left alone on purpose before anything was written, such as ones that
    /// hold an excluded path.
    pub(crate) skipped: Vec<Failure>,
    /// Other conversations the provider removed along with the selected ones, such as Codex
    /// subagent threads. Their files are in the backup.
    pub(crate) also_removed: Vec<String>,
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

/// Deletes Codex threads by ID under a Codex home; one outcome per ID, in order.
type CodexDelete =
    fn(&Path, &Path, &[&str], &mut dyn FnMut(usize, usize, &str)) -> Vec<Result<(), String>>;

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
}

impl Job {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn skipped(&self) -> impl Iterator<Item = &Entry> {
        self.skipped.iter().map(|(entry, _)| entry)
    }
}

/// The excluded path that acting on `entry` would reach, if any. Paths are compared by
/// component, so an exclusion of `a/excluded` does not cover `a/excluded-old`. An exclusion
/// inside one of the entry's folders counts: moving the folder would carry it along.
pub(crate) fn protected_path<'a>(entry: &Entry, exclusions: &'a [PathBuf]) -> Option<&'a Path> {
    entry.paths.iter().find_map(|relative| {
        let relative = Path::new(relative);
        exclusions
            .iter()
            .find(|excluded| excluded.starts_with(relative) || relative.starts_with(excluded))
            .map(PathBuf::as_path)
    })
}

fn excluded_reason(path: &Path) -> String {
    format!(
        "Kept: it contains the excluded path {}. Remove the exclusion to delete it.",
        path.display()
    )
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
    if entries.is_empty() {
        return Err("No conversations are selected.".into());
    }
    let (current, sources) = app.state::<Store>().sources()?;
    if current != revision {
        return Err("Sources changed since this scan. Scan again before deleting.".into());
    }
    let source = sources
        .into_iter()
        .find(|source| source.provider == provider)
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
    let root = source.root;
    let (entries, skipped) = split_protected(entries, &source.exclusions);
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
        exclusions: source.exclusions,
        entries,
        skipped,
        tool,
        app_data_dir,
        scanned_at,
        codex_delete,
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
pub async fn plan_cleanup(app: AppHandle, selection: Selection) -> Result<Plan, String> {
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
    .map_err(|_| "Could not prepare the cleanup.".to_owned())?
}

pub(crate) fn total_bytes<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> u64 {
    entries
        .into_iter()
        .fold(0u64, |sum, entry| sum.saturating_add(entry.bytes))
}

/// Deletes the conversations of a reviewed manual selection, and nothing else.
#[tauri::command]
pub async fn run_cleanup(app: AppHandle, plan_id: u64) -> Result<Report, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ScanState>();
        let guard = state.inner().begin_cleanup()?;
        let (current, _) = context(&app, false)?;
        let plan = app.state::<Plans>().take(plan_id, current)?;
        let job = prepare_entries(&app, plan.provider, plan.scan, plan.entries)?;
        run_job(&app, &job, &guard)
    })
    .await
    .map_err(|_| "The cleanup stopped unexpectedly.".to_owned())?
}

/// Runs a prepared cleanup. The guard proves that no scan or other cleanup runs meanwhile.
pub(crate) fn run_job(app: &AppHandle, job: &Job, _guard: &CleanupGuard) -> Result<Report, String> {
    if let Some(message) = blocker(job) {
        return Err(message);
    }
    let staging = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())
        .and_then(|dir| backup_folder(&dir))?;
    execute_with(job, &staging, &mut |done, total, current_id| {
        let _ = app.emit(
            "cleanup:progress",
            CleanupProgress {
                done,
                total,
                current_id: current_id.to_owned(),
            },
        );
    })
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
                    also_removed = settle_codex_rest(&job.root, staging, &rest);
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
    })
}

/// Most bytes copied, rather than hard-linked, when backing up the Codex rollouts outside a
/// selection. Past this the cleanup is refused instead of filling the disk.
const CODEX_COPY_BUDGET: u64 = 2 * 1024 * 1024 * 1024;
/// Most rollouts and folders examined when backing up the rest of a Codex home.
const CODEX_REST_LIMIT: usize = 200_000;

/// Hard-links (or, within a budget, copies) every Codex rollout not in `selected` into the
/// backup, keeping its path. Returns their paths relative to the root. Any failure removes
/// what was staged and refuses the cleanup.
fn back_up_codex_rest(
    root: &Path,
    staging: &Path,
    selected: &HashSet<&str>,
) -> Result<Vec<String>, String> {
    let mut staged = Vec::new();
    let mut copied = 0u64;
    let mut seen = 0usize;
    let result = (|| {
        let mut pending: Vec<PathBuf> = ["sessions", "archived_sessions"]
            .iter()
            .map(PathBuf::from)
            .collect();
        while let Some(relative) = pending.pop() {
            let dir = inside(root, &relative.to_string_lossy())?;
            let items = match fs::read_dir(&dir) {
                Ok(items) => items,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err(CODEX_REST_FAILED.to_owned()),
            };
            for item in items {
                seen += 1;
                if seen > CODEX_REST_LIMIT {
                    return Err(CODEX_REST_FAILED.to_owned());
                }
                let item = item.map_err(|_| CODEX_REST_FAILED.to_owned())?;
                let kind = item.file_type().map_err(|_| CODEX_REST_FAILED.to_owned())?;
                let child = relative.join(item.file_name());
                if kind.is_dir() {
                    pending.push(child);
                    continue;
                }
                let name = item.file_name();
                let name = name.to_string_lossy();
                let text = child.to_string_lossy().into_owned();
                if !kind.is_file() || !name.starts_with("rollout-") || selected.contains(&*text) {
                    continue;
                }
                let target = staging.join(folder_name(Provider::Codex)).join(&child);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|_| CODEX_REST_FAILED.to_owned())?;
                }
                if fs::hard_link(item.path(), &target).is_err() {
                    let len = item.metadata().map(|meta| meta.len()).unwrap_or(u64::MAX);
                    copied = copied.saturating_add(len);
                    if copied > CODEX_COPY_BUDGET {
                        return Err(CODEX_REST_FAILED.to_owned());
                    }
                    fs::copy(item.path(), &target).map_err(|_| CODEX_REST_FAILED.to_owned())?;
                }
                staged.push(text);
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(staged),
        Err(reason) => {
            for relative in &staged {
                let _ = fs::remove_file(staging.join(folder_name(Provider::Codex)).join(relative));
            }
            Err(reason)
        }
    }
}

const CODEX_REST_FAILED: &str = "Codex can delete other threads with the selected ones, and they could not all be backed up first, so nothing was deleted.";

/// After a Codex deletion: drops the backup of each rollout outside the selection that is
/// still in place, and returns the IDs of those Codex removed, whose backup stays.
fn settle_codex_rest(root: &Path, staging: &Path, rest: &[String]) -> Vec<String> {
    let mut removed = Vec::new();
    for relative in rest {
        let still_there =
            inside(root, relative).is_ok_and(|path| fs::symlink_metadata(path).is_ok());
        if still_there {
            let _ = fs::remove_file(staging.join(folder_name(Provider::Codex)).join(relative));
        } else if let Some(id) = rollout_id(relative)
            && !removed.contains(&id)
        {
            removed.push(id);
        }
    }
    removed
}

/// The thread ID at the end of a rollout file name.
fn rollout_id(relative: &str) -> Option<String> {
    let name = Path::new(relative).file_name()?.to_str()?;
    let stem = name
        .strip_suffix(".jsonl.zst")
        .or_else(|| name.strip_suffix(".jsonl"))?;
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    is_uuid(id).then(|| id.to_owned())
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

/// A path from the snapshot, checked to stay inside the source root. The scanner never
/// follows links, so a folder on the way that is now a link was swapped in after the scan:
/// following it could reach files outside the source folder.
fn inside(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = Path::new(relative);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("The storage path is not inside the source folder.".into());
    }
    let mut path = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if parts.peek().is_some()
            && fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink())
        {
            return Err("A folder changed since the scan. Scan again.".into());
        }
    }
    Ok(path)
}

/// Fails when nothing of the entry is left, as after an earlier cleanup, or when any of its
/// files changed after the scan began: the conversation may be in use again, and the age and
/// grace period that selected it no longer hold.
fn unchanged(root: &Path, entry: &Entry, scanned_at: i64) -> Result<(), String> {
    let mut present = false;
    for relative in &entry.paths {
        let path = inside(root, relative)?;
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        present = true;
        if newest(&path, &meta, &mut 0).is_some_and(|time| time > scanned_at) {
            return Err("This conversation changed since the scan. Scan again.".into());
        }
    }
    if present {
        Ok(())
    } else {
        Err("This conversation is already gone. Scan again.".into())
    }
}

/// The latest modification time under a path, in seconds, without following links. Stops
/// after `MAX_CHECKED` items, which keeps the check bounded on unexpectedly large folders.
fn newest(path: &Path, meta: &fs::Metadata, seen: &mut usize) -> Option<i64> {
    const MAX_CHECKED: usize = 100_000;
    *seen += 1;
    let own = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|time| time.as_secs() as i64);
    if !meta.is_dir() {
        return own;
    }
    let mut latest = own;
    for item in fs::read_dir(path).into_iter().flatten().flatten() {
        if *seen >= MAX_CHECKED {
            break;
        }
        let Ok(child) = item.metadata() else { continue };
        latest = latest.max(newest(&item.path(), &child, seen));
    }
    latest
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
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for relative in entry.paths.iter().filter(|path| select(path)) {
        let source = inside(root, relative)?;
        match fs::symlink_metadata(&source) {
            Ok(meta) if meta.is_file() => files.push((relative, source)),
            Ok(meta) if meta.is_dir() => dirs.push((relative, source)),
            Ok(_) => return Err("Files changed since the scan. Scan again.".into()),
            Err(_) => {}
        }
    }
    for (relative, source) in files.into_iter().chain(dirs) {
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
fn codex_delete(
    codex: &Path,
    codex_home: &Path,
    ids: &[&str],
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Vec<Result<(), String>> {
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
        let total = ids.len();
        let mut results: Vec<Option<Result<(), String>>> = vec![None; total];
        let mut completed = 0usize;
        let mut stopped = None;
        for (chunk_idx, chunk) in ids.chunks(CODEX_BATCH).enumerate() {
            let offset = chunk_idx * CODEX_BATCH;
            let batch: Vec<serde_json::Value> = chunk
                .iter()
                .map(|id| serde_json::json!({ "threadId": id }))
                .collect();
            let status = server.call_batch("thread/delete", &batch, |local, outcome| {
                results[offset + local] = Some(outcome.map(|_| ()));
                completed += 1;
                on_progress(completed, total, chunk[local]);
            });
            // A dead or hung server would fail every later batch too; stop asking it.
            if let Err(message) = status {
                stopped = Some(message);
                break;
            }
        }
        let unanswered = stopped.unwrap_or_else(|| "Codex did not answer.".to_owned());
        Ok::<_, String>(
            results
                .into_iter()
                .map(|result| result.unwrap_or_else(|| Err(unanswered.clone())))
                .collect(),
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

    /// Writes every request before reading any answer, then reports each answer through
    /// `on_answer` with the request's index. `Err` means the server stopped answering: the
    /// requests not yet reported got no answer and may or may not have run.
    fn call_batch(
        &mut self,
        method: &str,
        params_list: &[serde_json::Value],
        mut on_answer: impl FnMut(usize, Result<serde_json::Value, String>),
    ) -> Result<(), String> {
        let mut pending = HashMap::with_capacity(params_list.len());
        for params in params_list {
            self.next += 1;
            pending.insert(self.next, pending.len());
            let message =
                serde_json::json!({ "id": self.next, "method": method, "params": params });
            let stdin = self.stdin.as_mut().ok_or("Codex closed its input.")?;
            writeln!(stdin, "{message}").map_err(|_| "Codex stopped responding.".to_owned())?;
        }
        self.stdin
            .as_mut()
            .ok_or("Codex closed its input.")?
            .flush()
            .map_err(|_| "Codex stopped responding.".to_owned())?;
        while !pending.is_empty() {
            let line = self
                .lines
                .recv_timeout(CALL_TIMEOUT)
                .map_err(|_| "Codex did not answer in time.".to_owned())?;
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            let Some(index) = message
                .get("id")
                .and_then(serde_json::Value::as_u64)
                .and_then(|id| pending.remove(&id))
            else {
                continue;
            };
            let outcome = match message.get("error") {
                Some(error) => Err(format!(
                    "Codex refused: {}",
                    error
                        .get("message")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("unknown error")
                )),
                None => Ok(message.get("result").cloned().unwrap_or_default()),
            };
            on_answer(index, outcome);
        }
        Ok(())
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
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start Antigravity: {error}"))?;
    // Read stderr on the side, so a full pipe never stalls agy.
    let (send, receive) = mpsc::channel();
    if let Some(mut stderr) = child.stderr.take() {
        thread::spawn(move || {
            let mut text = Vec::new();
            let _ = std::io::Read::read_to_end(&mut stderr, &mut text);
            let _ = send.send(text);
        });
    }
    let status =
        wait_or_kill(&mut child, CALL_TIMEOUT).map_err(|reason| format!("Antigravity {reason}"))?;
    if status.success() {
        Ok(())
    } else {
        let stderr = receive
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&stderr);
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
}

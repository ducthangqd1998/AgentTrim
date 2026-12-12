use crate::{
    cleanup_plan::Plans,
    history::{self, History, SourceTotals},
    settings::Store,
};
use agenttrim_scanner::{Cancelled, Coverage, Entry, Inventory, Provider, Source, decimal_bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, State, ipc::Channel};

#[derive(Default)]
pub struct ScanState(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    next_id: u64,
    running: Option<Job>,
    snapshot: Option<Snapshot>,
    /// A cleanup is changing provider storage; scans wait until it ends.
    cleaning: bool,
    /// Where the last snapshot is saved for the next launch.
    cache: Option<PathBuf>,
}

struct Job {
    id: u64,
    cancel: Arc<AtomicBool>,
}

/// Which conversations a cleanup acts on: one group of the current snapshot, optionally
/// narrowed to the given conversation IDs.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub scan_id: u64,
    pub provider: Provider,
    pub project: Option<String>,
    pub conversation_ids: Option<Vec<String>>,
}

use crate::error::{
    AppError, CLEANUP_RUNNING, SCAN_ALREADY_RUNNING, SCAN_RUNNING, SNAPSHOT_REPLACED,
    SNAPSHOT_RESTORED as RESTORED, WAIT_FOR_CLEANUP,
};

impl ScanState {
    /// Shows the snapshot saved at `cache` by an earlier session, if it was taken with these
    /// sources by this version of AgentTrim. It is for display only: cleanup needs a new scan.
    /// Later scans are saved there too.
    pub fn restore(&self, cache: PathBuf, revision: u64, sources: Option<&[Source]>) {
        let restored = sources.and_then(|sources| read_cache(&cache, sources));
        let Ok(mut inner) = self.0.lock() else { return };
        inner.cache = Some(cache);
        if let Some((finished_at, inventory)) = restored {
            inner.next_id += 1;
            let mut snapshot = Snapshot::new(inner.next_id, revision, inventory);
            snapshot.summary.finished_at = finished_at;
            snapshot.started_at = finished_at as i64;
            snapshot.summary.restored = true;
            inner.snapshot = Some(snapshot);
        }
    }

    /// The selected entries and the settings revision they were scanned with.
    pub fn select(&self, selection: &Selection) -> Result<(ScanInfo, Vec<Entry>), String> {
        let inner = self.0.lock().map_err(|_| "Scan state is unavailable.")?;
        let snapshot = inner
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.summary.scan_id == selection.scan_id)
            .ok_or(SNAPSHOT_REPLACED)?;
        if snapshot.summary.restored {
            return Err(RESTORED.into());
        }
        let entries: Vec<Entry> = snapshot
            .entries
            .iter()
            .filter(|entry| {
                entry.provider == selection.provider
                    && entry.project == selection.project
                    && selection
                        .conversation_ids
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&entry.conversation_id))
            })
            .cloned()
            .collect();
        if entries.is_empty() {
            return Err("No conversations are selected.".into());
        }
        Ok((snapshot.info(), entries))
    }

    /// Every entry of one provider in the given snapshot, with its settings revision.
    pub fn provider_entries(
        &self,
        scan_id: u64,
        provider: Provider,
    ) -> Result<(ScanInfo, Vec<Entry>), String> {
        let inner = self.0.lock().map_err(|_| "Scan state is unavailable.")?;
        let snapshot = inner
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.summary.scan_id == scan_id)
            .ok_or(SNAPSHOT_REPLACED)?;
        if snapshot.summary.restored {
            return Err(RESTORED.into());
        }
        let entries = snapshot
            .entries
            .iter()
            .filter(|entry| entry.provider == provider)
            .cloned()
            .collect();
        Ok((snapshot.info(), entries))
    }

    /// Marks a cleanup as running, so no scan starts until the guard is dropped, however the
    /// cleanup ends: an early return, an error or a panic.
    pub fn begin_cleanup(&self) -> Result<CleanupGuard<'_>, String> {
        let mut inner = self.0.lock().map_err(|_| "Scan state is unavailable.")?;
        if inner.running.is_some() {
            return Err(SCAN_RUNNING.into());
        }
        if inner.cleaning {
            return Err(CLEANUP_RUNNING.into());
        }
        inner.cleaning = true;
        Ok(CleanupGuard(self))
    }

    /// Whether a scan or a cleanup is running.
    pub fn busy(&self) -> bool {
        self.0
            .lock()
            .map_or(true, |inner| inner.running.is_some() || inner.cleaning)
    }

    /// The current snapshot's scan ID and scan info, if it may be cleaned from.
    /// Whether the given snapshot, saved or new, has this conversation.
    pub fn contains(&self, scan_id: u64, provider: Provider, id: &str) -> Result<bool, String> {
        let inner = self.0.lock().map_err(|_| "Scan state is unavailable.")?;
        Ok(inner
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.summary.scan_id == scan_id)
            .is_some_and(|snapshot| {
                snapshot
                    .entries
                    .iter()
                    .any(|entry| entry.provider == provider && entry.conversation_id == id)
            }))
    }

    /// Every project path in the current snapshot.
    pub fn projects(&self) -> Vec<String> {
        let Ok(inner) = self.0.lock() else {
            return Vec::new();
        };
        let mut projects: Vec<String> = inner
            .snapshot
            .iter()
            .flat_map(|snapshot| snapshot.entries.iter())
            .filter_map(|entry| entry.project.clone())
            .collect();
        projects.sort();
        projects.dedup();
        projects
    }

    pub fn current(&self) -> Result<(u64, ScanInfo), String> {
        let inner = self.0.lock().map_err(|_| "Scan state is unavailable.")?;
        let snapshot = inner.snapshot.as_ref().ok_or(SNAPSHOT_REPLACED)?;
        if snapshot.summary.restored {
            return Err(RESTORED.into());
        }
        Ok((snapshot.summary.scan_id, snapshot.info()))
    }

    pub fn stop(&self) {
        if let Ok(inner) = self.0.lock()
            && let Some(job) = &inner.running
        {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// Held while a cleanup changes provider storage. Dropping it lets scans start again.
#[must_use]
pub struct CleanupGuard<'a>(&'a ScanState);

impl Drop for CleanupGuard<'_> {
    fn drop(&mut self) {
        // A poisoned lock still holds the flag; clear it so later scans are not refused.
        let mut inner = match self.0.0.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        inner.cleaning = false;
    }
}

/// Issue codes that describe labels or deliberately skipped paths, not missing bytes.
const INFORMATIONAL: [&str; 3] = [
    "unavailableProjectMetadata",
    "skippedSensitiveName",
    "skippedLinkOrMount",
];

/// Why a source's scan result is incomplete, or `None` when it counted every byte it could
/// see. A code AgentTrim does not know counts as incomplete.
pub fn incomplete(coverage: &Coverage) -> Option<String> {
    if !coverage.recognized {
        return Some("Its storage could not be scanned.".into());
    }
    let missing: Vec<&str> = coverage
        .issues
        .keys()
        .map(String::as_str)
        .filter(|code| !INFORMATIONAL.contains(code))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let reasons: Vec<&str> = missing
        .iter()
        .map(|code| match *code {
            "entryLimit" => "the scan reached its file limit",
            "depthLimit" => "some folders are nested too deeply",
            "permissionDenied" | "ioError" | "missingPath" => "some files could not be read",
            "unsafeOrUnsupportedRoot" | "unsupportedLayout" | "unsupportedPlatform" => {
                "its folder could not be read safely"
            }
            "skippedSpecialFile" => "some special files were skipped",
            _ => "the scan reported an unexpected issue",
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    Some(format!(
        "Its scan is incomplete: {} ({}).",
        reasons.join("; "),
        missing.join(", ")
    ))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    scan_id: u64,
    scope_revision: u64,
    finished_at: u64,
    #[serde(serialize_with = "decimal_bytes")]
    bytes: u64,
    count: usize,
    partial: bool,
    /// Loaded from an earlier session: shown until a scan replaces it, never cleaned from.
    restored: bool,
    groups: Vec<Group>,
    sources: Vec<Coverage>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    provider: Provider,
    project: Option<String>,
    #[serde(serialize_with = "decimal_bytes")]
    bytes: u64,
    count: usize,
    modified_at: Option<i64>,
}

/// What a cleanup needs to know about the scan that found its entries.
#[derive(Clone, Copy, Debug)]
pub struct ScanInfo {
    /// The settings revision the scan used.
    pub revision: u64,
    /// When the scan started, in seconds since the epoch.
    pub started_at: i64,
}

struct Snapshot {
    started_at: i64,
    summary: Summary,
    entries: Vec<Entry>,
}

impl Snapshot {
    fn info(&self) -> ScanInfo {
        ScanInfo {
            revision: self.summary.scope_revision,
            started_at: self.started_at,
        }
    }

    fn new(scan_id: u64, scope_revision: u64, inventory: Inventory) -> Self {
        let mut group_map = BTreeMap::<(Provider, Option<String>), Group>::new();
        let mut total = 0u64;
        for entry in &inventory.entries {
            let group = group_map
                .entry((entry.provider, entry.project.clone()))
                .or_insert_with(|| Group {
                    provider: entry.provider,
                    project: entry.project.clone(),
                    bytes: 0,
                    count: 0,
                    modified_at: None,
                });
            total = total.saturating_add(entry.bytes);
            group.bytes = group.bytes.saturating_add(entry.bytes);
            group.count += 1;
            group.modified_at = group.modified_at.max(entry.modified_at);
        }
        let partial = inventory
            .sources
            .iter()
            .any(|source| incomplete(source).is_some());
        let summary = Summary {
            scan_id,
            scope_revision,
            finished_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_secs()),
            bytes: total,
            count: inventory.entries.len(),
            partial,
            restored: false,
            groups: group_map.into_values().collect(),
            sources: inventory.sources,
        };
        Self {
            // Callers that know when the scan began set it; until then cleanup sees every
            // file as changed since the scan.
            started_at: 0,
            summary,
            entries: inventory.entries,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Progress {
    Observed {
        scan_id: u64,
        provider: Provider,
        count: usize,
    },
    Finished {
        scan_id: u64,
        outcome: Outcome,
        sources: Vec<Coverage>,
    },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Complete,
    Partial,
    Cancelled,
    Failed,
    SettingsChanged,
}

#[tauri::command]
pub fn start_scan(app: AppHandle, on_progress: Channel<Progress>) -> Result<u64, AppError> {
    let (revision, sources) = app.state::<Store>().sources()?;
    if sources.is_empty() {
        return Err("Enable a source in Settings before scanning.".into());
    }
    let state = app.state::<ScanState>();
    let mut inner = state.0.lock().map_err(|_| "Scan state is unavailable.")?;
    if inner.running.is_some() {
        return Err(SCAN_ALREADY_RUNNING.into());
    }
    if inner.cleaning {
        return Err(WAIT_FOR_CLEANUP.into());
    }
    inner.next_id += 1;
    let id = inner.next_id;
    let cancel = Arc::new(AtomicBool::new(false));
    inner.running = Some(Job {
        id,
        cancel: cancel.clone(),
    });
    drop(inner);
    tauri::async_runtime::spawn_blocking(move || {
        let started_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs() as i64);
        // A panic must not leave the job registered, or every later scan is refused.
        let work = panic::catch_unwind(AssertUnwindSafe(|| {
            agenttrim_scanner::scan(&sources, &cancel, |provider, count| {
                let _ = on_progress.send(Progress::Observed {
                    scan_id: id,
                    provider,
                    count,
                });
            })
        }));
        let scope = Scope::of(&sources);
        let (outcome, sources) = finish(&app, id, revision, started_at, &scope, &cancel, work);
        let _ = on_progress.send(Progress::Finished {
            scan_id: id,
            outcome,
            sources,
        });
    });
    Ok(id)
}

fn finish(
    app: &AppHandle,
    id: u64,
    revision: u64,
    started_at: i64,
    scope: &[Scope],
    cancel: &AtomicBool,
    work: std::thread::Result<Result<Inventory, Cancelled>>,
) -> (Outcome, Vec<Coverage>) {
    // Aggregate before taking any lock.
    let (mut outcome, coverage, snapshot) = match work {
        Err(_) => (Outcome::Failed, Vec::new(), None),
        Ok(Err(Cancelled)) => (Outcome::Cancelled, Vec::new(), None),
        Ok(Ok(_)) if cancel.load(Ordering::Relaxed) => (Outcome::Cancelled, Vec::new(), None),
        Ok(Ok(inventory)) if !inventory.sources.iter().any(|source| source.recognized) => {
            (Outcome::Failed, inventory.sources, None)
        }
        Ok(Ok(inventory)) => {
            let coverage = inventory.sources.clone();
            let mut next = Snapshot::new(id, revision, inventory);
            next.started_at = started_at;
            let outcome = if next.summary.partial {
                Outcome::Partial
            } else {
                Outcome::Complete
            };
            (outcome, coverage, Some(next))
        }
    };
    let state = app.state::<ScanState>();
    if let Some(next) = snapshot {
        // Serialize before publishing, which moves the snapshot under the lock.
        let saved = serde_json::to_vec(&Cached {
            version: CACHE_VERSION,
            app: env!("CARGO_PKG_VERSION").into(),
            scope: scope.to_vec(),
            finished_at: next.summary.finished_at,
            entries: next.entries.clone(),
            sources: next.summary.sources.clone(),
        });
        let totals = history_totals(scope, &coverage, &next.entries);
        let scanned_at = next.summary.finished_at as i64;
        let mut cache = None;
        let published = app.state::<Store>().if_current(revision, || {
            state
                .0
                .lock()
                .map(|mut inner| {
                    cache.clone_from(&inner.cache);
                    inner.snapshot = Some(next);
                })
                .is_ok()
        });
        if matches!(published, Ok(Some(true))) {
            // Reviews of the replaced snapshot must not run against the new one.
            app.state::<Plans>().clear();
            // History is a convenience: a failed write never fails the scan.
            let _ = app.state::<History>().record_scan(scanned_at, &totals);
        }
        if let (Ok(Some(true)), Some(path), Ok(data)) = (&published, cache, saved) {
            // A missing cache only means the next launch starts empty.
            let _ = write_cache(&path, &data);
        }
        outcome = match published {
            Ok(Some(true)) => outcome,
            Ok(None) => Outcome::SettingsChanged,
            Ok(Some(false)) | Err(_) => Outcome::Failed,
        };
    }
    if let Ok(mut inner) = state.0.lock()
        && inner.running.as_ref().is_some_and(|job| job.id == id)
    {
        inner.running = None;
    }
    (outcome, coverage)
}

/// Bumped when the saved snapshot format changes.
const CACHE_VERSION: u32 = 1;
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024;

/// Per source of the scan: its scope key, whether it counted everything, and its totals by
/// project. Only numbers and hashed keys reach the history database.
fn history_totals(scope: &[Scope], coverage: &[Coverage], entries: &[Entry]) -> Vec<SourceTotals> {
    scope
        .iter()
        .filter_map(|source| {
            let coverage = coverage
                .iter()
                .find(|coverage| coverage.provider == source.provider)?;
            if !coverage.recognized {
                return None;
            }
            let mut projects = BTreeMap::<Option<String>, (usize, u64)>::new();
            for entry in entries
                .iter()
                .filter(|entry| entry.provider == source.provider)
            {
                let slot = projects.entry(entry.project.clone()).or_default();
                slot.0 += 1;
                slot.1 = slot.1.saturating_add(entry.bytes);
            }
            Some(SourceTotals {
                provider: source.provider,
                scope: history::scope_key_of(source.provider, &source.root, &source.exclusions),
                complete: incomplete(coverage).is_none(),
                projects: projects
                    .into_iter()
                    .map(|(project, (count, bytes))| (project, count, bytes))
                    .collect(),
            })
        })
        .collect()
}

/// One scanned source, to tell whether a saved snapshot covers what is scanned now.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Scope {
    provider: Provider,
    root: PathBuf,
    exclusions: Vec<PathBuf>,
}

impl Scope {
    fn of(sources: &[Source]) -> Vec<Self> {
        sources
            .iter()
            .map(|source| Self {
                provider: source.provider,
                root: source.root.clone(),
                exclusions: source.exclusions.clone(),
            })
            .collect()
    }
}

/// The last snapshot on disk: what each conversation is called and how big it is, with no
/// conversation content.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cached {
    version: u32,
    app: String,
    scope: Vec<Scope>,
    finished_at: u64,
    entries: Vec<Entry>,
    sources: Vec<Coverage>,
}

fn read_cache(path: &Path, sources: &[Source]) -> Option<(u64, Inventory)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CACHE_BYTES {
        return None;
    }
    let cached: Cached = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    (cached.version == CACHE_VERSION
        && cached.app == env!("CARGO_PKG_VERSION")
        && cached.scope == Scope::of(sources))
    .then_some({
        (
            cached.finished_at,
            Inventory {
                entries: cached.entries,
                sources: cached.sources,
            },
        )
    })
}

fn write_cache(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().ok_or(std::io::ErrorKind::NotFound)?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    std::io::Write::write_all(&mut file, data)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, ScanState>, scan_id: u64) -> Result<bool, String> {
    let inner = state.0.lock().map_err(|_| "Scan state is unavailable.")?;
    if let Some(job) = inner.running.as_ref().filter(|job| job.id == scan_id) {
        job.cancel.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub fn get_snapshot(state: State<'_, ScanState>) -> Result<Option<Summary>, String> {
    let inner = state.0.lock().map_err(|_| "Scan state is unavailable.")?;
    Ok(inner
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.summary.clone()))
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    Size,
    Modified,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub scan_id: u64,
    pub provider: Provider,
    pub project: Option<String>,
    pub sort: Sort,
    pub offset: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub entries: Vec<Entry>,
    pub next_offset: Option<usize>,
    pub total: usize,
}

/// Rows per page of `list_entries`.
pub const PAGE_SIZE: usize = 100;

/// One page of a group's entries, sorted with a total order: size or date, then ID, then
/// paths, so pages never repeat or skip an entry.
pub fn page(entries: &[Entry], query: &Query) -> Page {
    let mut matching: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.provider == query.provider && entry.project == query.project)
        .collect();
    matching.sort_unstable_by(|left, right| {
        match query.sort {
            Sort::Size => right.bytes.cmp(&left.bytes),
            Sort::Modified => right.modified_at.cmp(&left.modified_at),
        }
        .then_with(|| left.conversation_id.cmp(&right.conversation_id))
        .then_with(|| left.paths.cmp(&right.paths))
    });
    let total = matching.len();
    let offset = query.offset.min(total);
    let end = offset.saturating_add(PAGE_SIZE).min(total);
    Page {
        entries: matching[offset..end]
            .iter()
            .map(|entry| (*entry).clone())
            .collect(),
        next_offset: (end < total).then_some(end),
        total,
    }
}

#[tauri::command]
pub async fn list_entries(app: AppHandle, query: Query) -> Result<Page, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ScanState>();
        let inner = state.0.lock().map_err(|_| "Scan state is unavailable.")?;
        let snapshot = inner
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.summary.scan_id == query.scan_id)
            .ok_or(SNAPSHOT_REPLACED)?;
        Ok(page(&snapshot.entries, &query))
    })
    .await
    .map_err(|_| AppError::from("Could not read the snapshot page."))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use agenttrim_scanner::Mapping;

    fn source(root: &str) -> Source {
        Source {
            provider: Provider::Claude,
            root: PathBuf::from(root),
            exclusions: vec![],
        }
    }

    #[test]
    fn history_totals_group_by_project_and_mark_incomplete_sources() {
        let entry = |provider, project: Option<&str>, bytes| Entry {
            provider,
            conversation_id: "x".into(),
            project: project.map(str::to_owned),
            bytes,
            modified_at: None,
            paths: vec![],
            archived: None,
            mapping: Mapping::Recorded,
        };
        let scope = |provider| Scope {
            provider,
            root: PathBuf::from("/data"),
            exclusions: vec![],
        };
        let coverage = |provider, recognized, codes: &[&str]| Coverage {
            provider,
            recognized,
            issues: codes.iter().map(|code| ((*code).to_owned(), 1)).collect(),
        };
        let totals = history_totals(
            &[
                scope(Provider::Claude),
                scope(Provider::Codex),
                scope(Provider::Antigravity),
            ],
            &[
                coverage(Provider::Claude, true, &["skippedSensitiveName"]),
                coverage(Provider::Codex, true, &["unreadableEntry"]),
                coverage(Provider::Antigravity, false, &[]),
            ],
            &[
                entry(Provider::Claude, Some("/w/a"), 5),
                entry(Provider::Claude, Some("/w/a"), 7),
                entry(Provider::Claude, None, 1),
                entry(Provider::Codex, Some("/w/a"), 3),
            ],
        );
        // A source that could not be scanned records nothing.
        assert_eq!(totals.len(), 2);
        assert!(totals[0].complete);
        assert_eq!(
            totals[0].projects,
            vec![(None, 1, 1), (Some("/w/a".to_owned()), 2, 12)]
        );
        assert!(!totals[1].complete);
        assert_ne!(totals[0].scope, totals[1].scope);
    }

    #[test]
    fn a_saved_snapshot_is_restored_only_for_the_same_sources() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache/snapshot.json");
        let sources = [source("/data/claude")];
        let cached = Cached {
            version: CACHE_VERSION,
            app: env!("CARGO_PKG_VERSION").into(),
            scope: Scope::of(&sources),
            finished_at: 1_800_000_000,
            entries: vec![Entry {
                provider: Provider::Claude,
                conversation_id: "a".into(),
                project: Some("/work/a".into()),
                bytes: u64::MAX,
                modified_at: Some(1),
                paths: vec!["projects/a.jsonl".into()],
                archived: None,
                mapping: Mapping::Recorded,
            }],
            sources: vec![Coverage {
                provider: Provider::Claude,
                recognized: true,
                issues: BTreeMap::from([("skippedSensitiveName".to_owned(), 2)]),
            }],
        };
        write_cache(&path, &serde_json::to_vec(&cached).unwrap()).unwrap();

        let state = ScanState::default();
        state.restore(path.clone(), 7, Some(&sources));
        let summary = get_summary(&state).unwrap();
        assert!(summary.restored);
        assert_eq!(summary.finished_at, 1_800_000_000);
        assert_eq!(summary.scope_revision, 7);
        assert_eq!(summary.bytes, u64::MAX);
        assert!(!summary.partial);
        let selection = Selection {
            scan_id: summary.scan_id,
            provider: Provider::Claude,
            project: Some("/work/a".into()),
            conversation_ids: None,
        };
        assert_eq!(state.select(&selection).unwrap_err(), RESTORED);
        assert!(
            state
                .provider_entries(summary.scan_id, Provider::Claude)
                .is_err()
        );

        let other = ScanState::default();
        other.restore(path.clone(), 0, Some(&[source("/elsewhere")]));
        assert!(get_summary(&other).is_none());
        // Unreadable settings: nothing is restored, but later scans are still saved.
        let unread = ScanState::default();
        unread.restore(path.clone(), 0, None);
        assert!(get_summary(&unread).is_none());
        assert!(unread.0.lock().unwrap().cache.is_some());

        fs::write(&path, b"{").unwrap();
        let broken = ScanState::default();
        broken.restore(path, 0, Some(&sources));
        assert!(get_summary(&broken).is_none());
    }

    fn get_summary(state: &ScanState) -> Option<Summary> {
        let inner = state.0.lock().unwrap();
        inner
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.summary.clone())
    }

    #[test]
    fn a_cleanup_releases_the_scan_lock_however_it_ends() {
        let state = ScanState::default();
        let early = |state: &ScanState| -> Result<(), String> {
            let _guard = state.begin_cleanup()?;
            Err("failed early".into())
        };
        assert!(early(&state).is_err());
        assert!(!state.busy());

        let caught = panic::catch_unwind(AssertUnwindSafe(|| {
            let _guard = state.begin_cleanup().unwrap();
            panic!("provider call panicked");
        }));
        assert!(caught.is_err());
        assert!(!state.busy());

        // Two cleanups compete: the second is refused while the first holds the guard.
        let first = state.begin_cleanup().unwrap();
        assert!(state.busy());
        assert_eq!(
            state.begin_cleanup().err().as_deref(),
            Some("A cleanup is already running.")
        );
        drop(first);
        assert!(state.begin_cleanup().is_ok());
    }

    #[test]
    fn incomplete_coverage_is_classified_once() {
        let coverage = |recognized, codes: &[&str]| Coverage {
            provider: Provider::Codex,
            recognized,
            issues: codes.iter().map(|code| ((*code).to_owned(), 1)).collect(),
        };
        assert!(incomplete(&coverage(true, &[])).is_none());
        assert!(incomplete(&coverage(true, &INFORMATIONAL)).is_none());
        assert!(incomplete(&coverage(false, &[])).is_some());
        for code in ["entryLimit", "depthLimit", "ioError", "brandNew"] {
            let reason = incomplete(&coverage(true, &[code])).unwrap();
            assert!(reason.contains(code), "{reason}");
        }
    }

    /// Entries spread over many groups, with one large group and many equal sizes and
    /// dates, so the sort has to fall back to IDs and paths.
    fn synthetic(count: usize) -> Vec<Entry> {
        (0..count)
            .map(|index| {
                let large = index % 2 == 0;
                Entry {
                    provider: Provider::Codex,
                    conversation_id: format!("{:08x}-0000-0000-0000-{:012x}", index % 997, index),
                    project: Some(if large {
                        "/large".to_owned()
                    } else {
                        format!("/p{}", index % 500)
                    }),
                    bytes: (index % 7) as u64 * 1024,
                    modified_at: Some(1_800_000_000 - (index % 13) as i64),
                    paths: vec![format!("sessions/{index}.jsonl")],
                    archived: None,
                    mapping: Mapping::Recorded,
                }
            })
            .collect()
    }

    fn query(project: &str, sort: Sort, offset: usize) -> Query {
        Query {
            scan_id: 1,
            provider: Provider::Codex,
            project: Some(project.to_owned()),
            sort,
            offset,
        }
    }

    #[test]
    fn pages_are_stable_complete_and_bounded() {
        let entries = synthetic(10_000);
        for sort in [Sort::Size, Sort::Modified] {
            let mut seen = Vec::new();
            let mut offset = Some(0);
            while let Some(next) = offset {
                let page = page(&entries, &query("/large", sort, next));
                assert!(page.entries.len() <= PAGE_SIZE);
                assert_eq!(page.total, 5_000);
                seen.extend(page.entries.into_iter().map(|entry| entry.paths[0].clone()));
                offset = page.next_offset;
            }
            assert_eq!(seen.len(), 5_000);
            let unique: std::collections::HashSet<_> = seen.iter().collect();
            assert_eq!(unique.len(), 5_000);
            // The same query twice gives the same order.
            let again = page(&entries, &query("/large", sort, 0));
            assert_eq!(again.entries[0].paths, [seen[0].clone()]);
        }
        // An offset past the end returns an empty last page.
        let past = page(&entries, &query("/large", Sort::Size, 1_000_000));
        assert!(past.entries.is_empty());
        assert_eq!(past.next_offset, None);
        assert_eq!(page(&entries, &query("/none", Sort::Size, 0)).total, 0);
    }

    /// Times pages of a large in-memory snapshot. Not a pass/fail test:
    /// `cargo test --release -p agenttrim -- --ignored --nocapture pagination_cost`
    #[test]
    #[ignore = "measurement; run on demand"]
    fn pagination_cost() {
        for count in [10_000, 100_000] {
            let entries = synthetic(count);
            for (label, project) in [("large group", "/large"), ("small group", "/p1")] {
                let total = page(&entries, &query(project, Sort::Size, 0)).total;
                let last = total.saturating_sub(1) / PAGE_SIZE * PAGE_SIZE;
                for (which, offset) in [("first", 0), ("last", last)] {
                    let runs = 20;
                    let start = std::time::Instant::now();
                    for _ in 0..runs {
                        std::hint::black_box(page(&entries, &query(project, Sort::Size, offset)));
                    }
                    let each = start.elapsed() / runs;
                    println!("{count} entries, {label} ({total} rows), {which} page: {each:?}");
                }
            }
        }
    }
}

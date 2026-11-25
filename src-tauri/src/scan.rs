use crate::settings::Store;
use agenttrim_scanner::{Coverage, Entry, Inventory, Provider, decimal_bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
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
}

struct Job {
    id: u64,
    cancel: Arc<AtomicBool>,
}

impl ScanState {
    pub fn stop(&self) {
        if let Ok(inner) = self.0.lock()
            && let Some(job) = &inner.running
        {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }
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

struct Snapshot {
    summary: Summary,
    entries: Vec<Entry>,
}

impl Snapshot {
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
        let partial = inventory.sources.iter().any(|source| {
            !source.recognized
                || source
                    .issues
                    .keys()
                    .any(|code| *code != "unavailableProjectMetadata")
        });
        let summary = Summary {
            scan_id,
            scope_revision,
            finished_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_secs()),
            bytes: total,
            count: inventory.entries.len(),
            partial,
            groups: group_map.into_values().collect(),
            sources: inventory.sources,
        };
        Self {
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
pub fn start_scan(app: AppHandle, on_progress: Channel<Progress>) -> Result<u64, String> {
    let (revision, sources) = app.state::<Store>().sources()?;
    if sources.is_empty() {
        return Err("Enable a source in Settings before scanning.".into());
    }
    let state = app.state::<ScanState>();
    let mut inner = state.0.lock().map_err(|_| "Scan state is unavailable.")?;
    if inner.running.is_some() {
        return Err("A scan is already running.".into());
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
        let work = agenttrim_scanner::scan(&sources, &cancel, |provider, count| {
            let _ = on_progress.send(Progress::Observed {
                scan_id: id,
                provider,
                count,
            });
        });
        let mut coverage = Vec::new();
        let mut outcome = Outcome::SettingsChanged;
        let state = app.state::<ScanState>();
        let is_current = app.state::<Store>().if_current(revision, || {
            let Ok(mut inner) = state.0.lock() else {
                outcome = Outcome::Failed;
                return;
            };
            if !inner.running.as_ref().is_some_and(|job| job.id == id) {
                return;
            }
            inner.running = None;
            if cancel.load(Ordering::Relaxed) {
                outcome = Outcome::Cancelled;
                return;
            }
            match work {
                Ok(inventory) => {
                    coverage = inventory.sources.clone();
                    if !coverage.iter().any(|source| source.recognized) {
                        outcome = Outcome::Failed;
                        return;
                    }
                    let next = Snapshot::new(id, revision, inventory);
                    outcome = if next.summary.partial {
                        Outcome::Partial
                    } else {
                        Outcome::Complete
                    };
                    inner.snapshot = Some(next);
                }
                Err(_) => outcome = Outcome::Cancelled,
            }
        });
        if !is_current
            && let Ok(mut inner) = state.0.lock()
            && inner.running.as_ref().is_some_and(|job| job.id == id)
        {
            inner.running = None;
        }
        let _ = on_progress.send(Progress::Finished {
            scan_id: id,
            outcome,
            sources: coverage,
        });
    });
    Ok(id)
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    Size,
    Modified,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    scan_id: u64,
    provider: Provider,
    project: Option<String>,
    sort: Sort,
    offset: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    entries: Vec<Entry>,
    next_offset: Option<usize>,
    total: usize,
}

#[tauri::command]
pub async fn list_entries(app: AppHandle, query: Query) -> Result<Page, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ScanState>();
        let inner = state.0.lock().map_err(|_| "Scan state is unavailable.")?;
        let snapshot = inner
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.summary.scan_id == query.scan_id)
            .ok_or("This snapshot has been replaced. Open its project again.")?;
        let mut entries: Vec<_> = snapshot
            .entries
            .iter()
            .filter(|entry| entry.provider == query.provider && entry.project == query.project)
            .collect();
        entries.sort_unstable_by(|left, right| {
            match query.sort {
                Sort::Size => right.bytes.cmp(&left.bytes),
                Sort::Modified => right.modified_at.cmp(&left.modified_at),
            }
            .then_with(|| left.conversation_id.cmp(&right.conversation_id))
            .then_with(|| left.paths.cmp(&right.paths))
        });
        let total = entries.len();
        let offset = query.offset.min(total);
        let end = (offset + 100).min(total);
        Ok(Page {
            entries: entries[offset..end]
                .iter()
                .map(|entry| (*entry).clone())
                .collect(),
            next_offset: (end < total).then_some(end),
            total,
        })
    })
    .await
    .map_err(|_| "Could not read the snapshot page.".to_owned())?
}

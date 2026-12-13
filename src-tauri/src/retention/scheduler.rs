//! When rules run on their own, and what an automatic run does with a fresh scan.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Schedule {
    #[default]
    Off,
    /// Once each time AgentTrim opens.
    Launch,
    /// At most once a day while AgentTrim is open.
    Daily,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Automation {
    pub schedule: Schedule,
    /// Run only while a source's volume has less free space than this.
    pub low_space_gib: Option<u32>,
    /// The last automatic run, in seconds since the epoch.
    pub last_run: Option<i64>,
    pub last_result: Option<Summary>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Summary {
    pub deleted: usize,
    pub bytes: u64,
    pub failed: usize,
    /// Conversations a rule selected but an exclusion or a missing project kept.
    pub kept: usize,
    /// Providers whose rule could not run, and why.
    pub skipped: Vec<Skipped>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub provider: Provider,
    pub reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoReport {
    at: i64,
    #[serde(flatten)]
    pub(super) summary: Summary,
    /// The first reason a conversation was kept, if any was.
    first_failure: Option<String>,
    backups: Vec<Backup>,
}

pub(super) static LAUNCH_DONE: AtomicBool = AtomicBool::new(false);

pub(super) static RUNNING: AtomicBool = AtomicBool::new(false);

/// Whether an automatic run is due at `now`, by schedule alone.
pub fn due(automation: &Automation, launched: bool, now: i64) -> bool {
    match automation.schedule {
        Schedule::Off => false,
        Schedule::Launch => !launched,
        Schedule::Daily => automation.last_run.is_none_or(|last| now - last >= DAY),
    }
}

/// What an automatic run deletes from one scan: each provider's selection, and the
/// providers it leaves alone with the reason. A provider whose scan is incomplete is left
/// alone, since bytes it did not count could change what its rule selects. When a project is
/// kept, conversations without a project are never selected: one may belong to it.
pub fn automatic_selection(
    inventory: &Inventory,
    ruled: &[(Provider, Policy)],
    projects: &BTreeMap<String, ProjectRule>,
    pins: &BTreeMap<Provider, HashSet<String>>,
    now: i64,
) -> (Vec<(Provider, Selected, usize)>, Vec<Skipped>) {
    let protect_unassigned = projects
        .values()
        .any(|rule| matches!(rule, ProjectRule::Keep));
    let mut chosen = Vec::new();
    let mut skipped = Vec::new();
    for (provider, policy) in ruled {
        let provider = *provider;
        let coverage = inventory
            .sources
            .iter()
            .find(|coverage| coverage.provider == provider);
        let reason = match coverage {
            None => Some("Its storage could not be scanned.".to_owned()),
            Some(coverage) => crate::scan::incomplete(coverage),
        };
        if let Some(reason) = reason {
            skipped.push(Skipped { provider, reason });
            continue;
        }
        let entries: Vec<Entry> = inventory
            .entries
            .iter()
            .filter(|entry| entry.provider == provider)
            .cloned()
            .collect();
        let protect = Protect {
            pinned: pins.get(&provider).cloned().unwrap_or_default(),
            ..Protect::default()
        };
        let selected = select_with(
            &entries,
            policy,
            projects,
            now,
            protect_unassigned,
            &protect,
        );
        // Conversations the plain rule would take that the guard kept.
        let guarded = if protect_unassigned {
            select_with(&entries, policy, projects, now, false, &protect)
                .entries
                .len()
                .saturating_sub(selected.entries.len())
        } else {
            0
        };
        chosen.push((provider, selected, guarded));
    }
    (chosen, skipped)
}

/// Scans the sources that have a rule, then applies each rule to what the scan found.
pub(super) fn apply_all(
    app: &AppHandle,
    revision: u64,
    ruled: &[(Source, Policy)],
    projects: &BTreeMap<String, ProjectRule>,
    now: i64,
) -> Result<AutoReport, String> {
    let sources: Vec<Source> = ruled.iter().map(|(source, _)| source.clone()).collect();
    let scan = ScanInfo {
        revision,
        started_at: now,
    };
    let inventory = agenttrim_scanner::scan(&sources, &AtomicBool::new(false), |_, _| {})
        .map_err(|_| "The automatic scan was cancelled.".to_owned())?;
    let by_provider: Vec<(Provider, Policy)> = ruled
        .iter()
        .map(|(source, policy)| (source.provider, policy.clone()))
        .collect();
    let store = app.state::<Store>();
    let mut pins = BTreeMap::new();
    for (provider, _) in &by_provider {
        pins.insert(*provider, store.pinned(*provider)?);
    }
    let (chosen, skipped) = automatic_selection(&inventory, &by_provider, projects, &pins, now);
    let mut summary = Summary {
        skipped,
        ..Summary::default()
    };
    let mut first_failure = None;
    let mut backups = Vec::new();
    for (provider, selected, guarded) in chosen {
        summary.kept += guarded;
        if selected.entries.is_empty() {
            continue;
        }
        let state = app.state::<ScanState>();
        let outcome = state.inner().begin_cleanup().and_then(|guard| {
            cleanup::prepare_entries(app, provider, scan, selected.entries)
                .and_then(|job| cleanup::run_job(app, &job, &guard, Trigger::Schedule))
        });
        match outcome {
            Ok(report) => {
                summary.deleted += report.deleted;
                summary.bytes = summary.bytes.saturating_add(report.bytes);
                summary.failed += report.failed.len();
                summary.kept += report.skipped.len();
                if first_failure.is_none() {
                    first_failure = report.failed.first().map(|failure| failure.reason.clone());
                }
                backups.extend(report.backup);
            }
            Err(reason) => summary.skipped.push(Skipped { provider, reason }),
        }
    }
    Ok(AutoReport {
        at: now,
        summary,
        first_failure,
        backups,
    })
}

/// Whether any of these folders sits on a volume with less free space than `gib`. A folder
/// whose volume cannot be found does not count as low.
pub(super) fn low_space<'a>(roots: impl Iterator<Item = &'a Path>, gib: u32) -> bool {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return false;
    };
    let limit = u64::from(gib) * 1024 * MIB;
    roots.into_iter().any(|root| {
        disks
            .iter()
            .filter(|disk| root.starts_with(disk.mount_point()))
            .max_by_key(|disk| disk.mount_point().as_os_str().len())
            .is_some_and(|disk| disk.available_space() < limit)
    })
}

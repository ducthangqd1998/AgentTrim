//! Cleanup rules: which conversations a provider's rule would delete, and applying it.
//!
//! A rule combines an age limit and a size cap, as `journald` does with `MaxRetentionSec` and
//! `SystemMaxUse`. Applying a rule runs the same provider cleanup as a manual delete, with its
//! backup in the Trash. Some conversations are never selected, whatever the rule says:
//!
//! - every conversation in a project the user keeps;
//! - the newest `KEEP_NEWEST` conversations of each project, so a rule never empties one;
//! - anything modified in the last `GRACE_SECONDS`, which may still be in use;
//! - anything without a modification time, whose age is unknown.
//!
//! A rule with neither limit selects nothing.
//!
//! A project can override its provider's rule with a `ProjectRule`, keyed by its path so one
//! exception covers every provider: keep it, or delete its conversations after its own age.
//! The size cap stays per provider; a project with its own age only loses conversations
//! sooner or later than the rest. The safeguards above still apply to it.
//!
//! Rules can also run on a schedule the user turns on: when AgentTrim opens, or once a day
//! while it is open, optionally only when a source's volume is low on free space. The app
//! asks `run_auto_cleanup` on launch and every few minutes; the command decides whether a run
//! is due, scans the sources that have a rule, applies each rule, and records the result.

use crate::{
    cleanup::{self, Backup, Report},
    cleanup_plan::{Context, Plans, Stored},
    scan::{ScanInfo, ScanState},
    settings::Store,
};
use agenttrim_scanner::{Entry, Inventory, Provider, Source, decimal_bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

pub const KEEP_NEWEST: usize = 3;
pub const GRACE_SECONDS: i64 = 24 * 60 * 60;
const DAY: i64 = 24 * 60 * 60;
const MIB: u64 = 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Policy {
    /// Delete conversations not modified for this many days.
    pub max_age_days: Option<u32>,
    /// Delete the oldest conversations until the provider uses at most this many MiB.
    pub max_mib: Option<u64>,
}

const MAX_DAYS: u32 = 3650;
/// The most projects that can have their own rule.
pub const MAX_PROJECT_RULES: usize = 512;

/// A project's exception to its provider's rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProjectRule {
    /// No rule ever deletes this project's conversations.
    Keep,
    /// Delete this project's conversations not modified for this many days, in place of the
    /// provider's age limit.
    MaxAge { days: u32 },
}

impl ProjectRule {
    pub fn validate(&self, project: &str) -> Result<(), String> {
        if project.is_empty() || project.len() > 4096 {
            return Err("Choose a project with a path.".into());
        }
        match self {
            Self::MaxAge { days } if !(1..=MAX_DAYS).contains(days) => {
                Err("Choose an age between 1 day and 10 years.".into())
            }
            _ => Ok(()),
        }
    }
}

/// Whether any project rule can delete something even without a provider rule.
pub fn deletes_by_itself(projects: &BTreeMap<String, ProjectRule>) -> bool {
    projects
        .values()
        .any(|rule| matches!(rule, ProjectRule::MaxAge { .. }))
}

impl Policy {
    pub fn validate(&self) -> Result<(), String> {
        if self
            .max_age_days
            .is_some_and(|days| !(1..=MAX_DAYS).contains(&days))
        {
            return Err("Choose an age between 1 day and 10 years.".into());
        }
        if self
            .max_mib
            .is_some_and(|mib| !(1..=100 * 1024 * 1024).contains(&mib))
        {
            return Err("Choose a size limit between 1 MiB and 100 TiB.".into());
        }
        Ok(())
    }

    pub fn is_active(&self) -> bool {
        self.max_age_days.is_some() || self.max_mib.is_some()
    }
}

/// What a rule selects from one provider's entries.
#[derive(Debug, Default)]
pub struct Selected {
    pub entries: Vec<Entry>,
    /// The provider stays above the size cap because the safeguards keep the rest.
    pub over_cap: bool,
}

/// Selects the entries `policy` and the `projects` exceptions would delete at time `now`
/// (seconds since the epoch).
pub fn select(
    entries: &[Entry],
    policy: &Policy,
    projects: &BTreeMap<String, ProjectRule>,
    now: i64,
) -> Selected {
    select_guarded(entries, policy, projects, now, false)
}

/// Like `select`. With `protect_unassigned`, conversations without a project are never
/// selected: one of them may belong to a project the user keeps. They still count toward
/// the size cap, so the cap never deletes more because of them.
pub fn select_guarded(
    entries: &[Entry],
    policy: &Policy,
    projects: &BTreeMap<String, ProjectRule>,
    now: i64,
    protect_unassigned: bool,
) -> Selected {
    if !policy.is_active() && !deletes_by_itself(projects) {
        return Selected::default();
    }
    let mut groups = BTreeMap::<Option<&str>, Vec<&Entry>>::new();
    for entry in entries {
        groups
            .entry(entry.project.as_deref())
            .or_default()
            .push(entry);
    }
    let recent = now.saturating_sub(GRACE_SECONDS);
    // Each eligible entry with the age after which it goes, if any.
    let mut eligible = Vec::<(&Entry, Option<u32>)>::new();
    for (project, mut list) in groups {
        if project.is_none() && protect_unassigned {
            continue;
        }
        let max_age = match project.and_then(|path| projects.get(path)) {
            Some(ProjectRule::Keep) => continue,
            Some(ProjectRule::MaxAge { days }) => Some(*days),
            None => policy.max_age_days,
        };
        // Newest first; an unknown time sorts last and is never eligible below.
        list.sort_by(|left, right| {
            right
                .modified_at
                .cmp(&left.modified_at)
                .then_with(|| left.conversation_id.cmp(&right.conversation_id))
        });
        eligible.extend(
            list.into_iter()
                .skip(KEEP_NEWEST)
                .filter(|entry| entry.modified_at.is_some_and(|time| time <= recent))
                .map(|entry| (entry, max_age)),
        );
    }
    // Oldest first, so the size cap removes the oldest conversations before newer ones.
    eligible.sort_by(|(left, _), (right, _)| {
        left.modified_at
            .cmp(&right.modified_at)
            .then_with(|| left.conversation_id.cmp(&right.conversation_id))
    });

    let mut chosen = vec![false; eligible.len()];
    let mut remaining: u64 = entries.iter().map(|entry| entry.bytes).sum();
    for (index, (entry, max_age)) in eligible.iter().enumerate() {
        let Some(days) = max_age else { continue };
        let cutoff = now.saturating_sub(i64::from(*days) * DAY);
        if entry.modified_at.is_some_and(|time| time < cutoff) {
            chosen[index] = true;
            remaining = remaining.saturating_sub(entry.bytes);
        }
    }
    let mut over_cap = false;
    if let Some(cap) = policy.max_mib.map(|mib| mib.saturating_mul(MIB)) {
        for (index, (entry, _)) in eligible.iter().enumerate() {
            if remaining <= cap {
                break;
            }
            if !chosen[index] {
                chosen[index] = true;
                remaining = remaining.saturating_sub(entry.bytes);
            }
        }
        over_cap = remaining > cap;
    }
    Selected {
        entries: eligible
            .into_iter()
            .zip(chosen)
            .filter(|(_, chosen)| *chosen)
            .map(|((entry, _), _)| entry.clone())
            .collect(),
        over_cap,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectShare {
    project: Option<String>,
    count: usize,
    #[serde(serialize_with = "decimal_bytes")]
    bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryPreview {
    conversation_id: String,
    modified_at: Option<i64>,
    #[serde(serialize_with = "decimal_bytes")]
    bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Confirms exactly this list with `run_retention`. Only a review has one; the preview
    /// in Settings does not.
    plan_id: Option<u64>,
    provider: Provider,
    count: usize,
    #[serde(serialize_with = "decimal_bytes")]
    bytes: u64,
    /// Affected projects, largest first.
    projects: Vec<ProjectShare>,
    /// Selected conversations (populated when reviewing a single project), largest first.
    entries: Vec<EntryPreview>,
    over_cap: bool,
    /// Conversations the rule selects but an exclusion protects. Not in `count` or `bytes`.
    excluded: usize,
    #[serde(serialize_with = "decimal_bytes")]
    excluded_bytes: u64,
    /// Why the rule cannot be applied now.
    blocker: Option<String>,
    /// The age after which the provider deletes conversations itself, if it does.
    provider_age_days: Option<u32>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

/// What the provider's rule selects from snapshot `scan_id` at `now`, optionally narrowed to
/// one project, with the rules revision it was selected under.
fn selected(
    app: &AppHandle,
    scan_id: u64,
    provider: Provider,
    project: Option<&str>,
    now: i64,
) -> Result<(ScanInfo, u64, Selected), String> {
    let store = app.state::<Store>();
    // Read the revisions first: a rule saved meanwhile bumps them, so a plan made from the
    // newer rule with the older revision is refused rather than run.
    let (_, rules_revision) = store.revisions()?;
    let policy = store.policy(provider)?;
    let projects = store.project_rules()?;
    let (scan, entries) = app
        .state::<ScanState>()
        .provider_entries(scan_id, provider)?;
    let mut selected = select(&entries, &policy, &projects, now);
    if let Some(path) = project {
        selected
            .entries
            .retain(|entry| entry.project.as_deref() == Some(path));
    }
    Ok((scan, rules_revision, selected))
}

/// The rule's plan for a provider, or one project of it, and the entries it would delete.
fn build_plan(
    app: &AppHandle,
    scan_id: u64,
    provider: Provider,
    project: Option<&str>,
) -> Result<(ScanInfo, u64, Plan, Vec<Entry>), String> {
    let (scan, rules_revision, selected) = selected(app, scan_id, provider, project, now())?;
    let (allowed, excluded, blocker) = if selected.entries.is_empty() {
        (Vec::new(), Vec::new(), None)
    } else {
        match cleanup::prepare_entries(app, provider, scan, selected.entries.clone()) {
            Ok(job) => {
                let blocker = cleanup::blocker(&job);
                let excluded: Vec<Entry> = job.skipped().cloned().collect();
                (job.entries().to_vec(), excluded, blocker)
            }
            Err(message) => (selected.entries.clone(), Vec::new(), Some(message)),
        }
    };
    let mut projects = BTreeMap::<Option<String>, (usize, u64)>::new();
    for entry in &allowed {
        let share = projects.entry(entry.project.clone()).or_default();
        share.0 += 1;
        share.1 = share.1.saturating_add(entry.bytes);
    }
    let mut projects: Vec<ProjectShare> = projects
        .into_iter()
        .map(|(project, (count, bytes))| ProjectShare {
            project,
            count,
            bytes,
        })
        .collect();
    projects.sort_by_key(|share| std::cmp::Reverse(share.bytes));
    let provider_age_days = match provider {
        Provider::Claude => app
            .state::<Store>()
            .sources()
            .ok()
            .and_then(|(_, sources)| {
                sources
                    .into_iter()
                    .find(|source| source.provider == Provider::Claude)
            })
            .and_then(|source| claude_cleanup_days(&source.root)),
        _ => None,
    };
    let mut entries: Vec<EntryPreview> = if project.is_some() {
        allowed
            .iter()
            .map(|entry| EntryPreview {
                conversation_id: entry.conversation_id.clone(),
                modified_at: entry.modified_at,
                bytes: entry.bytes,
            })
            .collect()
    } else {
        Vec::new()
    };
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    let plan = Plan {
        plan_id: None,
        provider,
        count: allowed.len(),
        bytes: cleanup::total_bytes(&allowed),
        projects,
        entries,
        over_cap: selected.over_cap,
        excluded: excluded.len(),
        excluded_bytes: cleanup::total_bytes(&excluded),
        blocker: blocker.filter(|_| !allowed.is_empty() || !excluded.is_empty()),
        provider_age_days,
    };
    Ok((scan, rules_revision, plan, allowed))
}

/// What a rule would delete now: totals for the preview in Settings. Confirms nothing.
#[tauri::command]
pub async fn plan_retention(
    app: AppHandle,
    scan_id: u64,
    provider: Provider,
    project: Option<String>,
) -> Result<Plan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        build_plan(&app, scan_id, provider, project.as_deref()).map(|(_, _, plan, _)| plan)
    })
    .await
    .map_err(|_| "Could not check the cleanup rule.".to_owned())?
}

/// Reviews what a rule would delete and keeps that list under a `planId`, which
/// `run_retention` confirms. Opening the review dialog calls this.
#[tauri::command]
pub async fn review_retention(
    app: AppHandle,
    scan_id: u64,
    provider: Provider,
    project: Option<String>,
) -> Result<Plan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (scope_revision, _) = app.state::<Store>().revisions()?;
        let (scan, rules_revision, mut plan, allowed) =
            build_plan(&app, scan_id, provider, project.as_deref())?;
        if !allowed.is_empty() {
            plan.plan_id = Some(app.state::<Plans>().insert(Stored {
                context: Context {
                    scan_id,
                    scope_revision,
                    rules_revision: Some(rules_revision),
                },
                scan,
                provider,
                project,
                entries: allowed,
            })?);
        }
        Ok(plan)
    })
    .await
    .map_err(|_| "Could not check the cleanup rule.".to_owned())?
}

/// The entries of a reviewed plan that the rule still selects at `now`. Same snapshot and
/// rules give the same or a larger selection, so this only drops entries, never adds.
pub fn still_selected(reviewed: Vec<Entry>, current: &Selected) -> Vec<Entry> {
    let current: std::collections::HashSet<(&str, &[String])> = current
        .entries
        .iter()
        .map(|entry| (entry.conversation_id.as_str(), entry.paths.as_slice()))
        .collect();
    reviewed
        .into_iter()
        .filter(|entry| current.contains(&(entry.conversation_id.as_str(), entry.paths.as_slice())))
        .collect()
}

/// Deletes the conversations of a reviewed rule plan, and nothing else.
#[tauri::command]
pub async fn run_retention(app: AppHandle, plan_id: u64) -> Result<Report, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ScanState>();
        let guard = state.inner().begin_cleanup()?;
        let (current, _) = cleanup::context(&app, true)?;
        let plan = app.state::<Plans>().take(plan_id, current)?;
        let (_, _, selected) = selected(
            &app,
            plan.context.scan_id,
            plan.provider,
            plan.project.as_deref(),
            now(),
        )?;
        let entries = still_selected(plan.entries, &selected);
        if entries.is_empty() {
            return Err("Nothing in this review matches the cleanup rule now.".into());
        }
        let job = cleanup::prepare_entries(&app, plan.provider, plan.scan, entries)?;
        cleanup::run_job(&app, &job, &guard)
    })
    .await
    .map_err(|_| "The cleanup stopped unexpectedly.".to_owned())?
}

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
    summary: Summary,
    /// The first reason a conversation was kept, if any was.
    first_failure: Option<String>,
    backups: Vec<Backup>,
}

static LAUNCH_DONE: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Whether an automatic run is due at `now`, by schedule alone.
pub fn due(automation: &Automation, launched: bool, now: i64) -> bool {
    match automation.schedule {
        Schedule::Off => false,
        Schedule::Launch => !launched,
        Schedule::Daily => automation.last_run.is_none_or(|last| now - last >= DAY),
    }
}

/// Runs the cleanup rules if a run is due. `None` means nothing ran.
#[tauri::command]
pub async fn run_auto_cleanup(app: AppHandle) -> Result<Option<AutoReport>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<Store>();
        let automation = store.automation()?;
        let now = now();
        if !due(&automation, LAUNCH_DONE.load(Ordering::Relaxed), now) {
            return Ok(None);
        }
        // The launch run happens at most once, on the first check: one whose conditions do
        // not hold is skipped, not postponed to later in the session. Only a scan or cleanup
        // in progress postpones it, to the next check.
        let settle = || LAUNCH_DONE.store(true, Ordering::Relaxed);
        // Unreadable settings wait for the user to review them.
        let Ok((revision, sources)) = store.sources() else {
            settle();
            return Ok(None);
        };
        let policies = store.policies()?;
        let projects = store.project_rules()?;
        // A project's own age applies under any provider, so then every source has a rule.
        let any_project = deletes_by_itself(&projects);
        let ruled: Vec<(Source, Policy)> = sources
            .into_iter()
            .filter_map(|source| {
                let policy = policies.get(&source.provider).cloned().unwrap_or_default();
                (policy.is_active() || any_project).then_some((source, policy))
            })
            .collect();
        if ruled.is_empty()
            || automation.low_space_gib.is_some_and(|gib| {
                !low_space(ruled.iter().map(|(source, _)| source.root.as_path()), gib)
            })
        {
            settle();
            return Ok(None);
        }
        if app.state::<ScanState>().busy() || RUNNING.swap(true, Ordering::AcqRel) {
            return Ok(None);
        }
        settle();
        // Cleared on drop, so a panic in a provider call does not stop later runs.
        struct Running;
        impl Drop for Running {
            fn drop(&mut self) {
                RUNNING.store(false, Ordering::Release);
            }
        }
        let running = Running;
        let report = apply_all(&app, revision, &ruled, &projects, now);
        drop(running);
        let report = report?;
        store.record_automation(|automation| {
            automation.last_run = Some(now);
            automation.last_result = Some(report.summary.clone());
        })?;
        Ok(Some(report))
    })
    .await
    .map_err(|_| "The automatic cleanup stopped unexpectedly.".to_owned())?
}

/// What an automatic run deletes from one scan: each provider's selection, and the
/// providers it leaves alone with the reason. A provider whose scan is incomplete is left
/// alone, since bytes it did not count could change what its rule selects. When a project is
/// kept, conversations without a project are never selected: one may belong to it.
pub fn automatic_selection(
    inventory: &Inventory,
    ruled: &[(Provider, Policy)],
    projects: &BTreeMap<String, ProjectRule>,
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
        let selected = select_guarded(&entries, policy, projects, now, protect_unassigned);
        // Conversations the plain rule would take that the guard kept.
        let guarded = if protect_unassigned {
            select(&entries, policy, projects, now)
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
fn apply_all(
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
    let (chosen, skipped) = automatic_selection(&inventory, &by_provider, projects, now);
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
                .and_then(|job| cleanup::run_job(app, &job, &guard))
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
fn low_space<'a>(roots: impl Iterator<Item = &'a Path>, gib: u32) -> bool {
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

/// Claude Code deletes sessions older than `cleanupPeriodDays` (30 by default) when it
/// starts. `None` if its settings cannot be read.
fn claude_cleanup_days(root: &Path) -> Option<u32> {
    let path = root.join("settings.json");
    let data = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => fs::read(&path).ok()?,
        Ok(_) => return None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(30),
        Err(_) => return None,
    };
    let settings: serde_json::Value = serde_json::from_slice(&data).ok()?;
    match settings.get("cleanupPeriodDays") {
        None => Some(30),
        Some(days) => days.as_u64().and_then(|days| u32::try_from(days).ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agenttrim_scanner::Mapping;

    const NOW: i64 = 1_800_000_000;

    fn entry(id: &str, project: Option<&str>, days_old: i64, mib: u64) -> Entry {
        Entry {
            provider: Provider::Codex,
            conversation_id: id.to_owned(),
            project: project.map(str::to_owned),
            bytes: mib * MIB,
            modified_at: Some(NOW - days_old * DAY),
            paths: vec![],
            archived: None,
            mapping: Mapping::Recorded,
        }
    }

    fn ids(selected: &Selected) -> Vec<&str> {
        selected
            .entries
            .iter()
            .map(|entry| entry.conversation_id.as_str())
            .collect()
    }

    fn none() -> BTreeMap<String, ProjectRule> {
        BTreeMap::new()
    }

    fn project(name: &str, ages: &[i64]) -> Vec<Entry> {
        ages.iter()
            .enumerate()
            .map(|(index, age)| entry(&format!("{name}{index}"), Some(name), *age, 10))
            .collect()
    }

    #[test]
    fn an_empty_rule_selects_nothing() {
        let entries = project("/a", &[100, 200, 300, 400, 500]);
        assert!(
            select(&entries, &Policy::default(), &none(), NOW)
                .entries
                .is_empty()
        );
    }

    #[test]
    fn age_rule_keeps_the_newest_of_each_project() {
        let mut entries = project("/a", &[100, 200, 300, 400, 5]);
        entries.extend(project("/b", &[100, 200]));
        let policy = Policy {
            max_age_days: Some(30),
            ..Policy::default()
        };
        // /a keeps its 3 newest (5, 100, 200 days); /b has only 2, so it keeps both.
        assert_eq!(
            ids(&select(&entries, &policy, &none(), NOW)),
            ["/a3", "/a2"]
        );
    }

    #[test]
    fn kept_recent_and_undated_entries_are_never_selected() {
        let mut entries = project("/kept", &[100, 200, 300, 400]);
        entries.extend(project("/a", &[100, 101, 102, 0, 103]));
        let mut undated = entry("undated", Some("/a"), 0, 10);
        undated.modified_at = None;
        entries.push(undated);
        let policy = Policy {
            max_age_days: Some(1),
            ..Policy::default()
        };
        let projects = BTreeMap::from([("/kept".to_owned(), ProjectRule::Keep)]);
        // /a newest three: a3 (today), a0, a1. a3 is also within the grace period.
        assert_eq!(
            ids(&select(&entries, &policy, &projects, NOW)),
            ["/a4", "/a2"]
        );
    }

    #[test]
    fn size_cap_removes_the_oldest_first_and_reports_what_it_cannot_reach() {
        let entries = project("/a", &[1, 2, 3, 10, 20, 30]);
        let policy = Policy {
            max_mib: Some(40),
            ..Policy::default()
        };
        let selected = select(&entries, &policy, &none(), NOW);
        // 60 MiB in all: the two oldest bring it to 40 MiB.
        assert_eq!(ids(&selected), ["/a5", "/a4"]);
        assert!(!selected.over_cap);

        let policy = Policy {
            max_mib: Some(10),
            ..Policy::default()
        };
        let selected = select(&entries, &policy, &none(), NOW);
        // The three newest stay, so 30 MiB remains above the 10 MiB cap.
        assert_eq!(ids(&selected), ["/a5", "/a4", "/a3"]);
        assert!(selected.over_cap);
    }

    #[test]
    fn age_and_size_combine() {
        let entries = project("/a", &[1, 2, 3, 10, 20, 40, 50]);
        let policy = Policy {
            max_age_days: Some(30),
            max_mib: Some(40),
        };
        // Age takes 50 and 40 days (50 MiB left); the cap then takes 20 days.
        assert_eq!(
            ids(&select(&entries, &policy, &none(), NOW)),
            ["/a6", "/a5", "/a4"]
        );
    }

    #[test]
    fn a_project_age_replaces_the_provider_age() {
        let mut entries = project("/short", &[1, 2, 3, 10, 20]);
        entries.extend(project("/long", &[1, 2, 3, 40, 100]));
        entries.extend(project("/default", &[1, 2, 3, 40, 100]));
        let projects = BTreeMap::from([
            ("/short".to_owned(), ProjectRule::MaxAge { days: 7 }),
            ("/long".to_owned(), ProjectRule::MaxAge { days: 60 }),
        ]);
        let policy = Policy {
            max_age_days: Some(30),
            ..Policy::default()
        };
        assert_eq!(
            ids(&select(&entries, &policy, &projects, NOW)),
            ["/default4", "/long4", "/default3", "/short4", "/short3"]
        );
        // Without a provider rule only the project's own age applies.
        assert_eq!(
            ids(&select(&entries, &Policy::default(), &projects, NOW)),
            ["/long4", "/short4", "/short3"]
        );
    }

    #[test]
    fn the_size_cap_skips_kept_projects_and_includes_ones_with_their_own_age() {
        let mut entries = project("/kept", &[1, 2, 3, 400]);
        entries.extend(project("/own", &[1, 2, 3, 300]));
        let projects = BTreeMap::from([
            ("/kept".to_owned(), ProjectRule::Keep),
            ("/own".to_owned(), ProjectRule::MaxAge { days: 365 }),
        ]);
        let policy = Policy {
            max_mib: Some(70),
            ..Policy::default()
        };
        let selected = select(&entries, &policy, &projects, NOW);
        assert_eq!(ids(&selected), ["/own3"]);
        assert!(!selected.over_cap);
    }

    #[test]
    fn schedules_decide_when_a_run_is_due() {
        let mut automation = Automation::default();
        assert!(!due(&automation, false, NOW));
        automation.schedule = Schedule::Launch;
        assert!(due(&automation, false, NOW));
        assert!(!due(&automation, true, NOW));
        automation.schedule = Schedule::Daily;
        assert!(due(&automation, true, NOW));
        automation.last_run = Some(NOW - DAY + 60);
        assert!(!due(&automation, true, NOW));
        automation.last_run = Some(NOW - DAY);
        assert!(due(&automation, true, NOW));
    }

    #[test]
    #[cfg(unix)]
    fn free_space_is_read_from_the_volume_of_a_folder() {
        let roots = [Path::new("/")];
        // No volume has 100,000 GiB free; every working volume has more than 0.
        assert!(low_space(roots.iter().copied(), 100_000));
        assert!(!low_space([Path::new("relative")].into_iter(), 100_000));
    }

    #[test]
    fn rules_are_validated() {
        assert!(Policy::default().validate().is_ok());
        let bad_age = Policy {
            max_age_days: Some(0),
            ..Policy::default()
        };
        assert!(bad_age.validate().is_err());
        assert!(ProjectRule::Keep.validate("/a").is_ok());
        assert!(ProjectRule::Keep.validate("").is_err());
        assert!(ProjectRule::MaxAge { days: 0 }.validate("/a").is_err());
        assert!(ProjectRule::MaxAge { days: 30 }.validate("/a").is_ok());
    }

    #[test]
    fn claude_cleanup_period_is_read_from_its_settings() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(claude_cleanup_days(root.path()), Some(30));
        fs::write(
            root.path().join("settings.json"),
            r#"{"cleanupPeriodDays": 90}"#,
        )
        .unwrap();
        assert_eq!(claude_cleanup_days(root.path()), Some(90));
        fs::write(root.path().join("settings.json"), r#"{"theme": "dark"}"#).unwrap();
        assert_eq!(claude_cleanup_days(root.path()), Some(30));
        fs::write(root.path().join("settings.json"), "not json").unwrap();
        assert_eq!(claude_cleanup_days(root.path()), None);
    }

    /// S03: five conversations aged 1, 2, 3, 30 and 31 days at T.
    fn aging_fixture() -> Vec<Entry> {
        [1, 2, 3, 30, 31]
            .iter()
            .map(|days| entry(&format!("d{days}"), Some("/p"), *days, 1))
            .collect()
    }

    fn thirty_days() -> Policy {
        Policy {
            max_age_days: Some(30),
            max_mib: None,
        }
    }

    #[test]
    fn the_selection_grows_as_time_passes() {
        let entries = aging_fixture();
        assert_eq!(
            ids(&select(&entries, &thirty_days(), &none(), NOW)),
            ["d31"]
        );
        assert_eq!(
            ids(&select(&entries, &thirty_days(), &none(), NOW + 1)),
            ["d31", "d30"]
        );
    }

    #[test]
    fn a_plan_reviewed_at_t_confirms_only_what_was_shown() {
        use crate::cleanup_plan::{Context, Plans, Stored};
        let entries = aging_fixture();
        let context = Context {
            scan_id: 1,
            scope_revision: 1,
            rules_revision: Some(1),
        };
        let plans = Plans::default();
        let reviewed = select(&entries, &thirty_days(), &none(), NOW);
        let id = plans
            .insert(Stored {
                context,
                scan: ScanInfo {
                    revision: 1,
                    started_at: NOW,
                },
                provider: Provider::Codex,
                project: None,
                entries: reviewed.entries,
            })
            .unwrap();
        // Confirmed a second later: the rule now selects more, the plan does not grow.
        let plan = plans.take(id, context).unwrap();
        let later = select(&entries, &thirty_days(), &none(), NOW + 1);
        let confirmed = still_selected(plan.entries, &later);
        let confirmed: Vec<&str> = confirmed
            .iter()
            .map(|entry| entry.conversation_id.as_str())
            .collect();
        assert_eq!(confirmed, ["d31"]);
    }

    #[test]
    fn a_reviewed_entry_the_rule_no_longer_selects_is_dropped() {
        let entries = aging_fixture();
        let reviewed = select(&entries, &thirty_days(), &none(), NOW + 1).entries;
        let keep = BTreeMap::from([("/p".to_owned(), ProjectRule::Keep)]);
        let now_kept = select(&entries, &thirty_days(), &keep, NOW + 1);
        assert!(still_selected(reviewed, &now_kept).is_empty());
    }

    // ---- S06: automatic runs skip incomplete scans ------------------------------------

    fn coverage(provider: Provider, issues: &[&str]) -> agenttrim_scanner::Coverage {
        agenttrim_scanner::Coverage {
            provider,
            recognized: true,
            issues: issues.iter().map(|code| ((*code).to_owned(), 1)).collect(),
        }
    }

    fn old(provider: Provider, id: &str, project: Option<&str>) -> Entry {
        Entry {
            provider,
            ..entry(id, project, 100, 1)
        }
    }

    fn inventory(claude_issues: &[&str], codex_issues: &[&str]) -> Inventory {
        let mut entries = Vec::new();
        for provider in [Provider::Codex, Provider::Claude] {
            for index in 0..5 {
                entries.push(old(provider, &format!("{provider:?}{index}"), Some("/p")));
            }
        }
        Inventory {
            entries,
            sources: vec![
                coverage(Provider::Codex, codex_issues),
                coverage(Provider::Claude, claude_issues),
            ],
        }
    }

    fn ruled() -> Vec<(Provider, Policy)> {
        vec![
            (Provider::Codex, thirty_days()),
            (Provider::Claude, thirty_days()),
        ]
    }

    #[test]
    fn only_completely_scanned_providers_are_cleaned_automatically() {
        let (chosen, skipped) =
            automatic_selection(&inventory(&["entryLimit"], &[]), &ruled(), &none(), NOW);
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].0, Provider::Codex);
        assert_eq!(chosen[0].1.entries.len(), 2);
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].provider, Provider::Claude);
        assert!(
            skipped[0].reason.contains("entryLimit"),
            "{}",
            skipped[0].reason
        );

        let (_, skipped) = automatic_selection(
            &inventory(&["depthLimit"], &["ioError"]),
            &ruled(),
            &none(),
            NOW,
        );
        assert_eq!(skipped.len(), 2);
    }

    #[test]
    fn informational_codes_do_not_stop_a_run_and_unknown_ones_do() {
        let (chosen, skipped) = automatic_selection(
            &inventory(&["skippedSensitiveName", "skippedLinkOrMount"], &[]),
            &ruled(),
            &none(),
            NOW,
        );
        assert_eq!(chosen.len(), 2);
        assert!(skipped.is_empty());

        let (chosen, skipped) =
            automatic_selection(&inventory(&["someNewCode"], &[]), &ruled(), &none(), NOW);
        assert_eq!(chosen.len(), 1);
        assert_eq!(skipped[0].provider, Provider::Claude);

        let mut unrecognized = inventory(&[], &[]);
        unrecognized.sources[1].recognized = false;
        let (_, skipped) = automatic_selection(&unrecognized, &ruled(), &none(), NOW);
        assert_eq!(skipped.len(), 1);
        // A provider missing from the scan altogether is skipped too.
        let mut missing = inventory(&[], &[]);
        missing.sources.pop();
        let (_, skipped) = automatic_selection(&missing, &ruled(), &none(), NOW);
        assert_eq!(skipped.len(), 1);
    }

    #[test]
    fn unassigned_conversations_are_protected_when_a_project_is_kept() {
        let mut inventory = inventory(&["unavailableProjectMetadata"], &[]);
        for index in 0..5 {
            inventory
                .entries
                .push(old(Provider::Claude, &format!("unassigned{index}"), None));
        }
        let rules = vec![(Provider::Claude, thirty_days())];
        // Without a kept project the unassigned group follows the rule like any other.
        let (chosen, _) = automatic_selection(&inventory, &rules, &none(), NOW);
        assert_eq!(chosen[0].1.entries.len(), 4);
        assert_eq!(chosen[0].2, 0);

        let keep = BTreeMap::from([("/kept".to_owned(), ProjectRule::Keep)]);
        let (chosen, skipped) = automatic_selection(&inventory, &rules, &keep, NOW);
        assert!(skipped.is_empty());
        let selected = &chosen[0].1.entries;
        assert_eq!(selected.len(), 2);
        assert!(selected.iter().all(|entry| entry.project.is_some()));
        assert_eq!(chosen[0].2, 2);

        // An always-kept project is never cleaned automatically.
        let keep_p = BTreeMap::from([("/p".to_owned(), ProjectRule::Keep)]);
        let (chosen, _) = automatic_selection(&inventory, &rules, &keep_p, NOW);
        assert!(chosen[0].1.entries.is_empty());
    }
}

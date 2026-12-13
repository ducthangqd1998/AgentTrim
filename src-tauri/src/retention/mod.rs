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

use crate::error::AppError;
use crate::{
    cleanup::{self, Backup, Report},
    cleanup_plan::{Context, Plans, Stored},
    history::Trigger,
    scan::{ScanInfo, ScanState},
    settings::Store,
};
use agenttrim_scanner::{Entry, Inventory, Provider, Source, decimal_bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

mod policy;
mod scheduler;
mod simulate;
#[cfg(test)]
mod tests;

pub use policy::*;
pub use scheduler::*;
pub use simulate::*;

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
    let protect = Protect {
        pinned: store.pinned(provider)?,
        ..Protect::default()
    };
    let mut selected = select_with(&entries, &policy, &projects, now, false, &protect);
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
) -> Result<Plan, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        build_plan(&app, scan_id, provider, project.as_deref()).map(|(_, _, plan, _)| plan)
    })
    .await
    .map_err(|_| AppError::from("Could not check the cleanup rule."))?
    .map_err(|error: String| AppError::from(error))
}

/// Reviews what a rule would delete and keeps that list under a `planId`, which
/// `run_retention` confirms. Opening the review dialog calls this.
#[tauri::command]
pub async fn review_retention(
    app: AppHandle,
    scan_id: u64,
    provider: Provider,
    project: Option<String>,
) -> Result<Plan, AppError> {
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
    .map_err(|_| AppError::from("Could not check the cleanup rule."))?
    .map_err(|error: String| AppError::from(error))
}

/// Deletes the conversations of a reviewed rule plan, and nothing else.
#[tauri::command]
pub async fn run_retention(app: AppHandle, plan_id: u64) -> Result<Report, AppError> {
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
        cleanup::run_job(&app, &job, &guard, Trigger::Rule)
    })
    .await
    .map_err(|_| AppError::from("The cleanup stopped unexpectedly."))?
    .map_err(|error: String| AppError::from(error))
}

/// Runs the cleanup rules if a run is due. `None` means nothing ran.
#[tauri::command]
pub async fn run_auto_cleanup(app: AppHandle) -> Result<Option<AutoReport>, AppError> {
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
        // A read-only provider is never scanned or cleaned by a schedule.
        let ruled: Vec<(Source, Policy)> = sources
            .into_iter()
            .filter(|source| source.provider.can_clean())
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
    .map_err(|_| AppError::from("The automatic cleanup stopped unexpectedly."))?
    .map_err(|error: String| AppError::from(error))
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

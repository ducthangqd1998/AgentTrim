//! Trying a draft rule on the current snapshot without saving it, reviewing it or deleting
//! anything. The selection is the one `review_retention` would make with the same rule at
//! the same time.

use super::*;
use crate::cleanup::protected_path;
use std::path::PathBuf;

/// Why a conversation the draft does not select stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stay {
    Pinned,
    KeptProject,
    Newest,
    Recent,
    NoDate,
    /// Selected, but holds an excluded path.
    Excluded,
    /// Within the limits.
    WithinLimits,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Simulation {
    #[serde(serialize_with = "decimal_bytes")]
    pub before: u64,
    #[serde(serialize_with = "decimal_bytes")]
    pub after: u64,
    pub selected: usize,
    #[serde(serialize_with = "decimal_bytes")]
    pub selected_bytes: u64,
    /// Conversations left alone, by reason.
    pub kept: BTreeMap<Stay, usize>,
    /// The safeguards keep the provider above the draft's size limit.
    pub over_cap: bool,
    pub keep_newest: usize,
}

pub const MAX_KEEP_NEWEST: u32 = 100;

/// What `policy` would select from `entries` at `now`, with the reasons for the rest.
pub fn simulate(
    entries: &[Entry],
    policy: &Policy,
    projects: &BTreeMap<String, ProjectRule>,
    protect: &Protect,
    exclusions: &[PathBuf],
    now: i64,
) -> Simulation {
    let selected = select_with(entries, policy, projects, now, false, protect);
    let chosen: HashSet<(&str, &[String])> = selected
        .entries
        .iter()
        .map(|entry| (entry.conversation_id.as_str(), entry.paths.as_slice()))
        .collect();
    // The newest of each project, as the selection ranks them.
    let mut by_project = BTreeMap::<Option<&str>, Vec<&Entry>>::new();
    for entry in entries {
        by_project
            .entry(entry.project.as_deref())
            .or_default()
            .push(entry);
    }
    let mut newest = HashSet::new();
    for list in by_project.values_mut() {
        list.sort_by(|left, right| {
            right
                .modified_at
                .cmp(&left.modified_at)
                .then_with(|| left.conversation_id.cmp(&right.conversation_id))
        });
        newest.extend(
            list.iter()
                .take(protect.keep_newest)
                .map(|entry| (entry.conversation_id.as_str(), entry.paths.as_slice())),
        );
    }
    let recent = now.saturating_sub(GRACE_SECONDS);
    let mut kept = BTreeMap::<Stay, usize>::new();
    let (mut count, mut bytes) = (0usize, 0u64);
    for entry in entries {
        let key = (entry.conversation_id.as_str(), entry.paths.as_slice());
        let reason = if chosen.contains(&key) {
            if protected_path(entry, exclusions).is_some() {
                Stay::Excluded
            } else {
                count += 1;
                bytes = bytes.saturating_add(entry.bytes);
                continue;
            }
        } else if protect.pinned.contains(&entry.conversation_id) {
            Stay::Pinned
        } else if entry
            .project
            .as_deref()
            .is_some_and(|path| matches!(projects.get(path), Some(ProjectRule::Keep)))
        {
            Stay::KeptProject
        } else if newest.contains(&key) {
            Stay::Newest
        } else if entry.modified_at.is_none() {
            Stay::NoDate
        } else if entry.modified_at.is_some_and(|time| time > recent) {
            Stay::Recent
        } else {
            Stay::WithinLimits
        };
        *kept.entry(reason).or_default() += 1;
    }
    let before = entries
        .iter()
        .fold(0u64, |sum, entry| sum.saturating_add(entry.bytes));
    Simulation {
        before,
        after: before.saturating_sub(bytes),
        selected: count,
        selected_bytes: bytes,
        kept,
        over_cap: selected.over_cap,
        keep_newest: protect.keep_newest,
    }
}

/// Tries a draft rule on snapshot `scan_id`. Saves nothing, issues no `planId`, runs nothing.
#[tauri::command]
pub async fn simulate_retention(
    app: AppHandle,
    scan_id: u64,
    provider: Provider,
    policy: Policy,
    keep_newest: Option<u32>,
) -> Result<Simulation, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        policy.validate()?;
        let keep_newest = keep_newest.unwrap_or(KEEP_NEWEST as u32);
        if keep_newest > MAX_KEEP_NEWEST {
            return Err(format!("Keep at most {MAX_KEEP_NEWEST} per project."));
        }
        let store = app.state::<Store>();
        let projects = store.project_rules()?;
        let pinned = store.pinned(provider)?;
        let (_, sources) = store.sources()?;
        let exclusions = sources
            .into_iter()
            .find(|source| source.provider == provider)
            .map(|source| source.exclusions)
            .unwrap_or_default();
        let (_, entries) = app
            .state::<ScanState>()
            .provider_entries(scan_id, provider)?;
        Ok(simulate(
            &entries,
            &policy,
            &projects,
            &Protect {
                pinned,
                keep_newest: keep_newest as usize,
            },
            &exclusions,
            now(),
        ))
    })
    .await
    .map_err(|_| AppError::from("Could not try the rule."))?
    .map_err(|error: String| AppError::from(error))
}

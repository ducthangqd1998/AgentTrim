//! Suggestions of what to review for cleanup, each with the reason it was suggested.
//!
//! A suggestion never deletes anything: its reviewable part is split by provider and project,
//! the same scope a manual cleanup takes, and opening one asks Rust for a new reviewed plan.
//! Conversations that a cleanup must not take, or whose origin is unclear, are listed as view
//! only with the reason. Totals count each conversation once, however many groups it is in.

use crate::{
    cleanup::{deletable_id, protected_path},
    error::AppError,
    history::{self, Growth},
    retention::{GRACE_SECONDS, ProjectRule},
    scan::ScanState,
    settings::Store,
};
use agenttrim_scanner::{Entry, Mapping, Provider, decimal_bytes};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
};
use tauri::{AppHandle, Manager};

const DAY: i64 = 24 * 60 * 60;
pub const OLD_DAYS: i64 = 90;
pub const LARGEST: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Old,
    Archived,
    Largest,
    Unmatched,
    Growing,
}

/// Why a suggested conversation can be looked at but not reviewed for deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    /// It holds an excluded path.
    Excluded,
    /// Its project is kept by a rule.
    KeptProject,
    /// Unassigned while a project is kept: it may belong to that project.
    MaybeKept,
    /// AgentTrim could not match it to its conversation with certainty.
    UnclearOrigin,
    /// No modification time was found.
    NoDate,
    /// Changed in the last 24 hours and may still be in use.
    Recent,
    /// Its ID is not one a provider accepts for deletion.
    UnexpectedId,
    /// AgentTrim only measures this provider.
    ReadOnly,
    /// Shown for context only, such as a fast-growing project.
    Informational,
}

/// The reviewable conversations of one suggestion within one provider and project.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub provider: Provider,
    pub project: Option<String>,
    pub conversation_ids: Vec<String>,
    #[serde(serialize_with = "decimal_bytes")]
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub kind: Kind,
    pub reason: String,
    pub reviewable: Vec<Scope>,
    pub count: usize,
    #[serde(serialize_with = "decimal_bytes")]
    pub bytes: u64,
    /// View-only conversations by reason.
    pub held: BTreeMap<Hold, usize>,
    pub held_count: usize,
    #[serde(serialize_with = "decimal_bytes")]
    pub held_bytes: u64,
    /// The projects a growth suggestion is about, to open them.
    pub projects: Vec<(Provider, Option<String>)>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recommendations {
    pub scan_id: u64,
    pub suggestions: Vec<Suggestion>,
    /// Reviewable conversations across all suggestions, each counted once.
    pub count: usize,
    #[serde(serialize_with = "decimal_bytes")]
    pub bytes: u64,
}

/// What the suggestions are drawn from.
pub struct Input<'a> {
    pub entries: &'a [Entry],
    pub exclusions: &'a HashMap<Provider, Vec<PathBuf>>,
    pub projects: &'a BTreeMap<String, ProjectRule>,
    /// Projects that grew most recently, from storage history.
    pub growing: &'a [Growth],
    pub now: i64,
}

fn hold(entry: &Entry, input: &Input) -> Option<Hold> {
    if !entry.provider.can_clean() {
        return Some(Hold::ReadOnly);
    }
    let exclusions = input
        .exclusions
        .get(&entry.provider)
        .map_or(&[][..], Vec::as_slice);
    if protected_path(entry, exclusions).is_some() {
        return Some(Hold::Excluded);
    }
    match entry.project.as_deref() {
        Some(project) if matches!(input.projects.get(project), Some(ProjectRule::Keep)) => {
            return Some(Hold::KeptProject);
        }
        None if input
            .projects
            .values()
            .any(|rule| matches!(rule, ProjectRule::Keep)) =>
        {
            return Some(Hold::MaybeKept);
        }
        _ => {}
    }
    if entry.mapping != Mapping::Recorded {
        return Some(Hold::UnclearOrigin);
    }
    match entry.modified_at {
        None => return Some(Hold::NoDate),
        Some(time) if time > input.now.saturating_sub(GRACE_SECONDS) => {
            return Some(Hold::Recent);
        }
        _ => {}
    }
    if !deletable_id(&entry.conversation_id) {
        return Some(Hold::UnexpectedId);
    }
    None
}

/// Identity of an entry within a snapshot: one source per provider, so provider and ID.
fn identity(entry: &Entry) -> (Provider, &str) {
    (entry.provider, entry.conversation_id.as_str())
}

fn suggestion(
    kind: Kind,
    reason: String,
    members: Vec<&Entry>,
    input: &Input,
    informational: bool,
) -> Option<Suggestion> {
    let mut seen = HashSet::new();
    let mut scopes = BTreeMap::<(Provider, Option<String>), Scope>::new();
    let mut held = BTreeMap::<Hold, usize>::new();
    let (mut count, mut bytes, mut held_count, mut held_bytes) = (0, 0u64, 0, 0u64);
    for entry in members {
        if !seen.insert(identity(entry)) {
            continue;
        }
        let reason = if informational {
            Some(Hold::Informational)
        } else {
            hold(entry, input)
        };
        if let Some(reason) = reason {
            *held.entry(reason).or_default() += 1;
            held_count += 1;
            held_bytes = held_bytes.saturating_add(entry.bytes);
            continue;
        }
        let scope = scopes
            .entry((entry.provider, entry.project.clone()))
            .or_insert_with(|| Scope {
                provider: entry.provider,
                project: entry.project.clone(),
                conversation_ids: Vec::new(),
                bytes: 0,
            });
        scope.conversation_ids.push(entry.conversation_id.clone());
        scope.bytes = scope.bytes.saturating_add(entry.bytes);
        count += 1;
        bytes = bytes.saturating_add(entry.bytes);
    }
    if count == 0 && held_count == 0 {
        return None;
    }
    let mut reviewable: Vec<Scope> = scopes.into_values().collect();
    reviewable.sort_by_key(|scope| std::cmp::Reverse(scope.bytes));
    Some(Suggestion {
        kind,
        reason,
        reviewable,
        count,
        bytes,
        held,
        held_count,
        held_bytes,
        projects: Vec::new(),
    })
}

pub fn recommend(scan_id: u64, input: &Input) -> Recommendations {
    let entries = input.entries;
    let cutoff = input.now.saturating_sub(OLD_DAYS * DAY);
    let mut suggestions = Vec::new();

    let old: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.modified_at.is_some_and(|time| time < cutoff))
        .collect();
    suggestions.extend(suggestion(
        Kind::Old,
        format!("Not changed in more than {OLD_DAYS} days."),
        old,
        input,
        false,
    ));

    let archived: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.provider == Provider::Codex && entry.archived == Some(true))
        .collect();
    suggestions.extend(suggestion(
        Kind::Archived,
        "Archived in Codex.".into(),
        archived,
        input,
        false,
    ));

    let mut largest: Vec<&Entry> = entries.iter().collect();
    largest.sort_by(|left, right| {
        right
            .bytes
            .cmp(&left.bytes)
            .then_with(|| identity(left).cmp(&identity(right)))
    });
    largest.truncate(LARGEST);
    suggestions.extend(suggestion(
        Kind::Largest,
        format!("Among the {LARGEST} largest conversations."),
        largest,
        input,
        false,
    ));

    let unmatched: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.mapping != Mapping::Recorded)
        .collect();
    suggestions.extend(suggestion(
        Kind::Unmatched,
        "Not matched to a project or conversation with certainty. Shown for reference only.".into(),
        unmatched,
        input,
        false,
    ));

    let growing: Vec<(Provider, Option<String>)> = input
        .growing
        .iter()
        .filter(|growth| growth.unassigned || growth.project.is_some())
        .map(|growth| (growth.provider, growth.project.clone()))
        .collect();
    let members: Vec<&Entry> = entries
        .iter()
        .filter(|entry| {
            growing
                .iter()
                .any(|(provider, project)| *provider == entry.provider && *project == entry.project)
        })
        .collect();
    if let Some(mut grown) = suggestion(
        Kind::Growing,
        "Grew the most in the last 30 days. Open the project to choose what to remove.".into(),
        members,
        input,
        true,
    ) {
        grown.projects = growing;
        suggestions.push(grown);
    }

    // Each reviewable conversation counts once toward the total.
    let mut seen = HashSet::new();
    let mut count = 0;
    let mut bytes = 0u64;
    let by_id: HashMap<(Provider, &str), &Entry> = entries
        .iter()
        .map(|entry| (identity(entry), entry))
        .collect();
    for scope in suggestions
        .iter()
        .flat_map(|suggestion| &suggestion.reviewable)
    {
        for id in &scope.conversation_ids {
            if seen.insert((scope.provider, id.as_str()))
                && let Some(entry) = by_id.get(&(scope.provider, id.as_str()))
            {
                count += 1;
                bytes = bytes.saturating_add(entry.bytes);
            }
        }
    }
    Recommendations {
        scan_id,
        suggestions,
        count,
        bytes,
    }
}

/// Suggestions for the given snapshot, within the sources enabled now.
#[tauri::command]
pub async fn get_recommendations(
    app: AppHandle,
    scan_id: u64,
) -> Result<Recommendations, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<Store>();
        let (_, sources) = store.sources()?;
        let projects = store.project_rules()?;
        let scans = app.state::<ScanState>();
        let mut entries = Vec::new();
        for source in &sources {
            let (_, mut list) = scans.provider_entries(scan_id, source.provider)?;
            entries.append(&mut list);
        }
        let exclusions: HashMap<Provider, Vec<PathBuf>> = sources
            .into_iter()
            .map(|source| (source.provider, source.exclusions))
            .collect();
        // Growth needs history; without it there is simply no growth suggestion.
        let growing = history::trends_for(&app, 30, None)
            .map(|trends| trends.projects)
            .unwrap_or_default();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_secs() as i64);
        Ok(recommend(
            scan_id,
            &Input {
                entries: &entries,
                exclusions: &exclusions,
                projects: &projects,
                growing: &growing,
                now,
            },
        ))
    })
    .await
    .map_err(|_| AppError::from("Could not prepare suggestions."))?
    .map_err(|error: String| AppError::from(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn id(index: u32) -> String {
        format!("00000000-0000-4000-8000-{index:012}")
    }

    fn entry(
        index: u32,
        provider: Provider,
        project: Option<&str>,
        age_days: i64,
        bytes: u64,
    ) -> Entry {
        Entry {
            provider,
            conversation_id: id(index),
            project: project.map(str::to_owned),
            bytes,
            modified_at: Some(NOW - age_days * DAY),
            paths: vec![format!("sessions/{index}.jsonl")],
            archived: None,
            mapping: Mapping::Recorded,
        }
    }

    fn run(
        entries: &[Entry],
        projects: &BTreeMap<String, ProjectRule>,
        growing: &[Growth],
    ) -> Recommendations {
        recommend(
            1,
            &Input {
                entries,
                exclusions: &HashMap::from([(
                    Provider::Claude,
                    vec![PathBuf::from("sessions/9.jsonl")],
                )]),
                projects,
                growing,
                now: NOW,
            },
        )
    }

    fn find(result: &Recommendations, kind: Kind) -> &Suggestion {
        result
            .suggestions
            .iter()
            .find(|suggestion| suggestion.kind == kind)
            .unwrap()
    }

    #[test]
    fn a_conversation_in_three_groups_counts_once() {
        let mut big_old_archived = entry(1, Provider::Codex, Some("/w/a"), 200, 1000);
        big_old_archived.archived = Some(true);
        let entries = vec![
            big_old_archived,
            entry(2, Provider::Codex, Some("/w/a"), 5, 10),
        ];
        let result = run(&entries, &BTreeMap::new(), &[]);
        for kind in [Kind::Old, Kind::Archived, Kind::Largest] {
            assert!(
                find(&result, kind).reviewable[0]
                    .conversation_ids
                    .contains(&id(1))
            );
        }
        assert_eq!(result.count, 2);
        assert_eq!(result.bytes, 1010);
    }

    #[test]
    fn kept_excluded_unclear_and_recent_conversations_are_view_only() {
        let mut unclear = entry(3, Provider::Antigravity, None, 200, 30);
        unclear.mapping = Mapping::ProviderUnverified;
        let mut undated = entry(4, Provider::Codex, Some("/w/b"), 200, 40);
        undated.modified_at = None;
        let mut odd_id = entry(5, Provider::Codex, Some("/w/b"), 20, 999_999);
        odd_id.conversation_id = "not-a-uuid".into();
        let entries = vec![
            entry(1, Provider::Codex, Some("/w/kept"), 200, 10),
            entry(9, Provider::Claude, Some("/w/b"), 200, 20),
            unclear,
            undated,
            odd_id,
            entry(6, Provider::Codex, Some("/w/b"), 0, 50),
            entry(7, Provider::Codex, None, 200, 60),
        ];
        let projects = BTreeMap::from([("/w/kept".to_owned(), ProjectRule::Keep)]);
        let result = run(&entries, &projects, &[]);
        let old = find(&result, Kind::Old);
        assert_eq!(old.count, 0);
        assert_eq!(
            old.held,
            BTreeMap::from([
                (Hold::Excluded, 1),
                (Hold::KeptProject, 1),
                (Hold::MaybeKept, 2),
            ])
        );
        let largest = find(&result, Kind::Largest);
        assert_eq!(largest.held[&Hold::UnexpectedId], 1);
        assert_eq!(largest.held[&Hold::Recent], 1);
        assert_eq!(largest.held[&Hold::NoDate], 1);
        // An unmatched artifact is never reviewable, even with no keep rule.
        let free = run(&entries[2..3], &BTreeMap::new(), &[]);
        assert_eq!(find(&free, Kind::Unmatched).count, 0);
        assert_eq!(free.count, 0);
        assert_eq!(result.count, 0);
    }

    #[test]
    fn reviewable_parts_are_split_by_provider_and_project() {
        let entries = vec![
            entry(1, Provider::Codex, Some("/w/a"), 200, 10),
            entry(2, Provider::Codex, Some("/w/b"), 200, 30),
            entry(3, Provider::Claude, Some("/w/a"), 200, 20),
            entry(4, Provider::Codex, Some("/w/a"), 200, 5),
        ];
        let old = run(&entries, &BTreeMap::new(), &[]);
        let scopes: Vec<(Provider, Option<&str>, usize, u64)> = find(&old, Kind::Old)
            .reviewable
            .iter()
            .map(|scope| {
                (
                    scope.provider,
                    scope.project.as_deref(),
                    scope.conversation_ids.len(),
                    scope.bytes,
                )
            })
            .collect();
        assert_eq!(
            scopes,
            vec![
                (Provider::Codex, Some("/w/b"), 1, 30),
                (Provider::Claude, Some("/w/a"), 1, 20),
                (Provider::Codex, Some("/w/a"), 2, 15),
            ]
        );
    }

    #[test]
    fn largest_keeps_twenty_and_growth_is_informational() {
        let entries: Vec<Entry> = (1..=25)
            .map(|index| entry(index, Provider::Codex, Some("/w/a"), 2, u64::from(index)))
            .collect();
        let growing = vec![Growth {
            provider: Provider::Codex,
            key: Some("k".into()),
            project: Some("/w/a".into()),
            unassigned: false,
            bytes: "100".into(),
        }];
        let result = run(&entries, &BTreeMap::new(), &growing);
        let largest = find(&result, Kind::Largest);
        assert_eq!(largest.count, LARGEST);
        assert!(!largest.reviewable[0].conversation_ids.contains(&id(1)));
        let grown = find(&result, Kind::Growing);
        assert_eq!(grown.count, 0);
        assert_eq!(grown.held[&Hold::Informational], 25);
        assert_eq!(
            grown.projects,
            vec![(Provider::Codex, Some("/w/a".to_owned()))]
        );
        assert_eq!(result.count, LARGEST);
        // Nothing old, nothing archived: those suggestions are left out.
        assert!(
            result
                .suggestions
                .iter()
                .all(|s| s.kind != Kind::Old && s.kind != Kind::Archived)
        );
    }
}

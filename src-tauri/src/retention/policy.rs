//! Which conversations a rule selects. Pure: time comes in as an argument, so every case is unit-tested without the app.

use super::*;

pub const KEEP_NEWEST: usize = 3;

pub const GRACE_SECONDS: i64 = 24 * 60 * 60;

pub(super) const DAY: i64 = 24 * 60 * 60;

pub(super) const MIB: u64 = 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Policy {
    /// Delete conversations not modified for this many days.
    pub max_age_days: Option<u32>,
    /// Delete the oldest conversations until the provider uses at most this many MiB.
    pub max_mib: Option<u64>,
}

pub(super) const MAX_DAYS: u32 = 3650;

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
#[cfg(test)]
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
#[cfg(test)]
pub fn select_guarded(
    entries: &[Entry],
    policy: &Policy,
    projects: &BTreeMap<String, ProjectRule>,
    now: i64,
    protect_unassigned: bool,
) -> Selected {
    select_with(
        entries,
        policy,
        projects,
        now,
        protect_unassigned,
        &Protect::default(),
    )
}

/// What else keeps conversations out of a rule's selection.
#[derive(Clone, Debug)]
pub struct Protect {
    /// Pinned conversation IDs. They are never selected but count toward the size cap.
    pub pinned: HashSet<String>,
    /// How many of each project's newest conversations are always kept.
    pub keep_newest: usize,
}

impl Default for Protect {
    fn default() -> Self {
        Self {
            pinned: HashSet::new(),
            keep_newest: KEEP_NEWEST,
        }
    }
}

/// Like `select_guarded`, with pins and a custom number of newest conversations to keep.
pub fn select_with(
    entries: &[Entry],
    policy: &Policy,
    projects: &BTreeMap<String, ProjectRule>,
    now: i64,
    protect_unassigned: bool,
    protect: &Protect,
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
                .skip(protect.keep_newest)
                .filter(|entry| !protect.pinned.contains(&entry.conversation_id))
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

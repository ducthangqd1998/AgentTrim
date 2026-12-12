//! Reviewed cleanups, kept in memory until they are confirmed once.
//!
//! A dialog shows what a cleanup would delete; confirming it must delete that list and no
//! more. The list is computed once, when the dialog asks for it, and kept here under a
//! `planId`. Confirming takes the plan out, so it runs at most once, and only while the
//! snapshot, the scanned sources and, for a rule, the rules are still the ones it was made
//! with. Anything else asks for a new review. The UI never sends paths: only the ID.

use crate::scan::ScanInfo;
use agenttrim_scanner::{Entry, Provider};
use std::{collections::VecDeque, sync::Mutex};

/// Plans kept at once. Opening more dialogs than this drops the oldest plan.
const MAX_LIVE: usize = 8;

/// What a plan depends on. A plan runs only while all of it is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    pub scan_id: u64,
    pub scope_revision: u64,
    /// The rules revision a rule-based plan was selected with. `None` for a manual
    /// selection, which no rule affects.
    pub rules_revision: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Stored {
    pub context: Context,
    pub scan: ScanInfo,
    pub provider: Provider,
    /// The project a review was narrowed to, if any.
    pub project: Option<String>,
    /// The reviewed entries, exactly as shown. Execution may drop some, never add.
    pub entries: Vec<Entry>,
}

#[derive(Default)]
pub struct Plans(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    next: u64,
    live: VecDeque<(u64, Stored)>,
}

pub const EXPIRED: &str = "This review is no longer current. Review the cleanup again.";

impl Plans {
    /// Keeps a plan and returns its ID.
    pub fn insert(&self, plan: Stored) -> Result<u64, String> {
        let mut inner = self
            .0
            .lock()
            .map_err(|_| "Cleanup plans are unavailable.")?;
        inner.next += 1;
        let id = inner.next;
        inner.live.push_back((id, plan));
        while inner.live.len() > MAX_LIVE {
            inner.live.pop_front();
        }
        Ok(id)
    }

    /// Takes a plan out, so no later call can run it, and checks that it still belongs to
    /// `current`. A rule plan compares the rules revision; a manual plan does not.
    pub fn take(&self, id: u64, current: Context) -> Result<Stored, String> {
        let plan = {
            let mut inner = self
                .0
                .lock()
                .map_err(|_| "Cleanup plans are unavailable.")?;
            let index = inner
                .live
                .iter()
                .position(|(live, _)| *live == id)
                .ok_or(EXPIRED)?;
            inner
                .live
                .remove(index)
                .map(|(_, plan)| plan)
                .ok_or(EXPIRED)?
        };
        let context = plan.context;
        let rules_match = context
            .rules_revision
            .is_none_or(|revision| current.rules_revision == Some(revision));
        if context.scan_id != current.scan_id
            || context.scope_revision != current.scope_revision
            || !rules_match
        {
            return Err(EXPIRED.into());
        }
        Ok(plan)
    }

    /// Drops every plan, as when a new snapshot replaces the one they were made from.
    pub fn clear(&self) {
        if let Ok(mut inner) = self.0.lock() {
            inner.live.clear();
        }
    }

    /// Drops the plans that depend on rules, as when a rule changes.
    pub fn clear_rules(&self) {
        if let Ok(mut inner) = self.0.lock() {
            inner
                .live
                .retain(|(_, plan)| plan.context.rules_revision.is_none());
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.lock().unwrap().live.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(scan_id: u64, rules: Option<u64>) -> Context {
        Context {
            scan_id,
            scope_revision: 1,
            rules_revision: rules,
        }
    }

    fn plan(context: Context) -> Stored {
        Stored {
            context,
            scan: ScanInfo {
                revision: 1,
                started_at: 0,
            },
            provider: Provider::Claude,
            project: None,
            entries: Vec::new(),
        }
    }

    #[test]
    fn a_plan_runs_once() {
        let plans = Plans::default();
        let id = plans.insert(plan(context(1, Some(4)))).unwrap();
        assert!(plans.take(id, context(1, Some(4))).is_ok());
        assert_eq!(plans.take(id, context(1, Some(4))).unwrap_err(), EXPIRED);
    }

    #[test]
    fn concurrent_confirmations_run_one_plan() {
        let plans = std::sync::Arc::new(Plans::default());
        let id = plans.insert(plan(context(1, None))).unwrap();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let plans = plans.clone();
                std::thread::spawn(move || plans.take(id, context(1, None)).is_ok())
            })
            .collect();
        let taken = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(|taken| *taken)
            .count();
        assert_eq!(taken, 1);
    }

    #[test]
    fn a_changed_snapshot_scope_or_rule_is_refused() {
        let plans = Plans::default();
        let unknown = plans.take(99, context(1, None)).unwrap_err();
        assert_eq!(unknown, EXPIRED);

        let id = plans.insert(plan(context(1, Some(4)))).unwrap();
        assert!(plans.take(id, context(2, Some(4))).is_err());
        let id = plans.insert(plan(context(1, Some(4)))).unwrap();
        assert!(plans.take(id, context(1, Some(5))).is_err());
        let id = plans.insert(plan(context(1, Some(4)))).unwrap();
        let mut moved = context(1, Some(4));
        moved.scope_revision = 2;
        assert!(plans.take(id, moved).is_err());

        // A manual selection does not depend on rules.
        let id = plans.insert(plan(context(1, None))).unwrap();
        assert!(plans.take(id, context(1, Some(9))).is_ok());
    }

    #[test]
    fn old_plans_are_dropped() {
        let plans = Plans::default();
        let first = plans.insert(plan(context(1, None))).unwrap();
        for _ in 0..MAX_LIVE {
            plans.insert(plan(context(1, None))).unwrap();
        }
        assert_eq!(plans.len(), MAX_LIVE);
        assert!(plans.take(first, context(1, None)).is_err());

        let rule = plans.insert(plan(context(1, Some(1)))).unwrap();
        let manual = plans.insert(plan(context(1, None))).unwrap();
        plans.clear_rules();
        assert!(plans.take(rule, context(1, Some(1))).is_err());
        assert!(plans.take(manual, context(1, None)).is_ok());
        plans.clear();
        assert_eq!(plans.len(), 0);
    }
}

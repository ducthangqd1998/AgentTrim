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
fn pinned_conversations_are_never_selected_but_count_toward_the_cap() {
    let entries = project("/a", &[1, 2, 3, 100, 200, 300]);
    let age = Policy {
        max_age_days: Some(30),
        ..Policy::default()
    };
    let pin = |ids: &[&str]| Protect {
        pinned: ids.iter().map(|id| (*id).to_owned()).collect(),
        ..Protect::default()
    };
    let rule = |policy: &Policy, protect: &Protect| {
        ids(&select_with(&entries, policy, &none(), NOW, false, protect))
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(rule(&age, &pin(&["/a5"])), ["/a4", "/a3"]);
    // 60 MiB with a 30 MiB cap: the pinned oldest stays, so the next ones go instead,
    // and its size still counts, so the cap cannot be reached.
    let cap = Policy {
        max_mib: Some(30),
        ..Policy::default()
    };
    let capped = select_with(&entries, &cap, &none(), NOW, false, &pin(&["/a5"]));
    assert_eq!(ids(&capped), ["/a4", "/a3"]);
    assert!(capped.over_cap);
    // Unpinned, the oldest goes first as usual.
    assert_eq!(rule(&cap, &Protect::default()), ["/a5", "/a4", "/a3"]);
    // Fewer newest kept is a parameter; the 24-hour grace stays.
    let keep_one = Protect {
        keep_newest: 1,
        ..Protect::default()
    };
    let everything = Policy {
        max_age_days: Some(1),
        ..Policy::default()
    };
    assert_eq!(
        rule(&everything, &keep_one),
        ["/a5", "/a4", "/a3", "/a2", "/a1"]
    );
}

#[test]
fn a_schedule_leaves_pinned_conversations_alone() {
    let entries = project("/a", &[1, 2, 3, 100, 200]);
    let inventory = Inventory {
        entries,
        sources: vec![agenttrim_scanner::Coverage {
            provider: Provider::Codex,
            recognized: true,
            issues: BTreeMap::new(),
        }],
    };
    let rules = vec![(
        Provider::Codex,
        Policy {
            max_age_days: Some(30),
            ..Policy::default()
        },
    )];
    let pins = BTreeMap::from([(Provider::Codex, HashSet::from(["/a4".to_owned()]))]);
    let (chosen, _) = automatic_selection(&inventory, &rules, &none(), &pins, NOW);
    assert_eq!(ids(&chosen[0].1), ["/a3"]);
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
    let (chosen, skipped) = automatic_selection(
        &inventory(&["entryLimit"], &[]),
        &ruled(),
        &none(),
        &BTreeMap::new(),
        NOW,
    );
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
        &BTreeMap::new(),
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
        &BTreeMap::new(),
        NOW,
    );
    assert_eq!(chosen.len(), 2);
    assert!(skipped.is_empty());

    let (chosen, skipped) = automatic_selection(
        &inventory(&["someNewCode"], &[]),
        &ruled(),
        &none(),
        &BTreeMap::new(),
        NOW,
    );
    assert_eq!(chosen.len(), 1);
    assert_eq!(skipped[0].provider, Provider::Claude);

    let mut unrecognized = inventory(&[], &[]);
    unrecognized.sources[1].recognized = false;
    let (_, skipped) = automatic_selection(&unrecognized, &ruled(), &none(), &BTreeMap::new(), NOW);
    assert_eq!(skipped.len(), 1);
    // A provider missing from the scan altogether is skipped too.
    let mut missing = inventory(&[], &[]);
    missing.sources.pop();
    let (_, skipped) = automatic_selection(&missing, &ruled(), &none(), &BTreeMap::new(), NOW);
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
    let (chosen, _) = automatic_selection(&inventory, &rules, &none(), &BTreeMap::new(), NOW);
    assert_eq!(chosen[0].1.entries.len(), 4);
    assert_eq!(chosen[0].2, 0);

    let keep = BTreeMap::from([("/kept".to_owned(), ProjectRule::Keep)]);
    let (chosen, skipped) = automatic_selection(&inventory, &rules, &keep, &BTreeMap::new(), NOW);
    assert!(skipped.is_empty());
    let selected = &chosen[0].1.entries;
    assert_eq!(selected.len(), 2);
    assert!(selected.iter().all(|entry| entry.project.is_some()));
    assert_eq!(chosen[0].2, 2);

    // An always-kept project is never cleaned automatically.
    let keep_p = BTreeMap::from([("/p".to_owned(), ProjectRule::Keep)]);
    let (chosen, _) = automatic_selection(&inventory, &rules, &keep_p, &BTreeMap::new(), NOW);
    assert!(chosen[0].1.entries.is_empty());
}

#[test]
fn the_last_day_is_protected_to_the_second() {
    // Three newer conversations fill the newest-three safeguard.
    let mut entries = project("/a", &[0, 0, 0]);
    let mut edge = entry("edge", Some("/a"), 0, 10);
    edge.modified_at = Some(NOW - GRACE_SECONDS);
    let mut inside = entry("inside", Some("/a"), 0, 10);
    inside.modified_at = Some(NOW - GRACE_SECONDS + 1);
    entries.extend([edge, inside]);
    let policy = Policy {
        max_mib: Some(1),
        ..Policy::default()
    };
    // Only a conversation at least 24 hours old can go, however far above the cap.
    assert_eq!(ids(&select(&entries, &policy, &none(), NOW)), ["edge"]);
}

#[test]
fn a_simulation_selects_what_the_review_would_and_says_why_the_rest_stays() {
    let mut entries = project("/a", &[0, 2, 3, 40, 50, 60]);
    entries.extend(project("/kept", &[90, 91, 92, 93]));
    let mut undated = entry("undated", Some("/a"), 70, 10);
    undated.modified_at = None;
    entries.push(undated);
    let mut excluded = entry("excluded", Some("/a"), 80, 10);
    excluded.paths = vec!["sessions/old".into()];
    entries.push(excluded);
    let projects = BTreeMap::from([("/kept".to_owned(), ProjectRule::Keep)]);
    let policy = Policy {
        max_age_days: Some(30),
        ..Policy::default()
    };
    let protect = Protect {
        pinned: HashSet::from(["/a4".to_owned()]),
        ..Protect::default()
    };
    let exclusions = [std::path::PathBuf::from("sessions/old")];
    let simulation = simulate(&entries, &policy, &projects, &protect, &exclusions, NOW);
    // The same rule, time and pins select the same conversations as a review, minus the
    // excluded one, which a review also leaves out.
    let reviewed = select_with(&entries, &policy, &projects, NOW, false, &protect);
    assert_eq!(ids(&reviewed), ["excluded", "/a5", "/a3"]);
    assert_eq!(simulation.selected, 2);
    assert_eq!(simulation.selected_bytes, 20 * MIB);
    assert_eq!(simulation.before, 120 * MIB);
    assert_eq!(simulation.after, 100 * MIB);
    assert_eq!(
        simulation.kept,
        BTreeMap::from([
            (Stay::Pinned, 1),
            (Stay::KeptProject, 4),
            (Stay::Newest, 3),
            (Stay::NoDate, 1),
            (Stay::Excluded, 1),
        ])
    );
    assert!(!simulation.over_cap);
}

#[test]
fn a_simulation_can_keep_a_different_number_of_newest_and_reports_the_cap() {
    let entries = project("/a", &[2, 3, 4, 40, 50]);
    let cap = Policy {
        max_mib: Some(10),
        ..Policy::default()
    };
    let three = simulate(&entries, &cap, &none(), &Protect::default(), &[], NOW);
    assert_eq!(three.selected, 2);
    assert!(three.over_cap);
    assert_eq!(three.kept[&Stay::Newest], 3);
    let one = Protect {
        keep_newest: 1,
        ..Protect::default()
    };
    let one = simulate(&entries, &cap, &none(), &one, &[], NOW);
    assert_eq!(one.selected, 4);
    assert!(!one.over_cap);
    assert_eq!(one.keep_newest, 1);
    // The 24-hour grace is not a parameter.
    let fresh = project("/b", &[0, 0, 0, 0]);
    let none_kept = Protect {
        keep_newest: 0,
        ..Protect::default()
    };
    let all = Policy {
        max_mib: Some(0),
        ..Policy::default()
    };
    let grace = simulate(&fresh, &all, &none(), &none_kept, &[], NOW);
    assert_eq!(grace.selected, 0);
    assert_eq!(grace.kept[&Stay::Recent], 4);
}

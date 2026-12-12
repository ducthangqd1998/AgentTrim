//! Local storage history: daily totals per provider and project, and a log of cleanups.
//!
//! The database belongs to AgentTrim alone (`history.sqlite` in its app data folder) and holds
//! only numbers: no conversation content, no file paths, and no project names. A project is
//! stored as a stable key, a 64-bit FNV-1a hash of its path, which the UI matches against the
//! current snapshot to show a name. A source's scope (provider, root and exclusions) is hashed
//! the same way: changing a root or an exclusion starts a new series, so totals are only ever
//! compared within one scope.
//!
//! Days are UTC calendar days, counted from 1970-01-01. A day keeps the latest complete scan;
//! an incomplete scan is kept only until a complete one replaces it, and never replaces one.
//! If the database cannot be opened, scans and cleanups go on without history.

use crate::{
    cleanup::{Backup, Report},
    error::AppError,
    scan::ScanState,
    settings::Store,
};
use agenttrim_scanner::{Provider, Source, decimal_bytes};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager};

const DAY: i64 = 24 * 60 * 60;
/// Project key of a provider's total row.
const TOTAL: &str = "*";
/// Project key of conversations without a project.
const UNASSIGNED: &str = "unassigned";

/// Schema migrations, applied in order; `PRAGMA user_version` records how many ran.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE daily (
        day INTEGER NOT NULL,
        scope TEXT NOT NULL,
        provider TEXT NOT NULL,
        project TEXT NOT NULL,
        scanned_at INTEGER NOT NULL,
        conversations INTEGER NOT NULL,
        bytes INTEGER NOT NULL,
        complete INTEGER NOT NULL,
        PRIMARY KEY (day, scope, provider, project)
    );",
    "CREATE TABLE runs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        at INTEGER NOT NULL,
        trigger TEXT NOT NULL,
        provider TEXT NOT NULL,
        deleted INTEGER NOT NULL,
        failed INTEGER NOT NULL,
        skipped INTEGER NOT NULL,
        bytes INTEGER NOT NULL,
        backup_kind TEXT,
        backup_name TEXT,
        backup_path TEXT
    );",
];

/// A 64-bit FNV-1a hash of the parts, each followed by a 0xff separator, as 16 hex digits.
/// It must stay the same across releases: stored keys depend on it.
pub fn stable_key(parts: &[&[u8]]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.iter().chain(std::iter::once(&0xff)) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// The key a project is stored under. Unassigned conversations have their own key.
pub fn project_key(project: Option<&str>) -> String {
    project.map_or_else(
        || UNASSIGNED.to_owned(),
        |path| stable_key(&[path.as_bytes()]),
    )
}

/// The key of one source's scan scope.
pub fn scope_key(source: &Source) -> String {
    scope_key_of(source.provider, &source.root, &source.exclusions)
}

pub fn scope_key_of(provider: Provider, root: &Path, exclusions: &[PathBuf]) -> String {
    let mut parts: Vec<Vec<u8>> = vec![
        provider_name(provider).as_bytes().to_vec(),
        root.to_string_lossy().into_owned().into_bytes(),
    ];
    let mut exclusions: Vec<String> = exclusions
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    exclusions.sort();
    parts.extend(exclusions.into_iter().map(String::into_bytes));
    let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    stable_key(&parts)
}

pub fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Codex => "codex",
        Provider::Antigravity => "antigravity",
        Provider::Claude => "claude",
        Provider::Gemini => "gemini",
    }
}

fn parse_provider(name: &str) -> Option<Provider> {
    match name {
        "codex" => Some(Provider::Codex),
        "antigravity" => Some(Provider::Antigravity),
        "claude" => Some(Provider::Claude),
        "gemini" => Some(Provider::Gemini),
        _ => None,
    }
}

/// UTC day number of a time in seconds since the epoch.
pub fn day_of(seconds: i64) -> i64 {
    seconds.div_euclid(DAY)
}

/// `YYYY-MM-DD` for a day number, by the proleptic Gregorian calendar.
pub fn day_label(day: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// What one scan found for one source, ready to record.
pub struct SourceTotals {
    pub provider: Provider,
    pub scope: String,
    pub complete: bool,
    /// Conversations and bytes by project; `None` is unassigned.
    pub projects: Vec<(Option<String>, usize, u64)>,
}

/// One stored daily row: day, provider, project key, bytes, complete.
pub type DailyRow = (i64, Provider, String, u64, bool);

pub struct History {
    conn: Mutex<Option<Connection>>,
}

fn clamp(bytes: u64) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

impl History {
    /// Opens or creates the database at `path` and brings its schema up to date. A database
    /// that cannot be used leaves history off.
    pub fn open(path: &Path) -> Self {
        let conn = (|| {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).ok()?;
            }
            let conn = Connection::open(path).ok()?;
            migrate(&conn).ok()?;
            Some(conn)
        })();
        Self {
            conn: Mutex::new(conn),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        Self {
            conn: Mutex::new(Some(conn)),
        }
    }

    fn with<T>(
        &self,
        action: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        let mut guard = self.conn.lock().map_err(|_| HISTORY_UNAVAILABLE)?;
        let conn = guard.as_mut().ok_or(HISTORY_UNAVAILABLE)?;
        action(conn).map_err(|_| HISTORY_UNAVAILABLE.to_owned())
    }

    /// Records one published scan taken at `scanned_at`.
    pub fn record_scan(&self, scanned_at: i64, sources: &[SourceTotals]) -> Result<(), String> {
        let day = day_of(scanned_at);
        self.with(|conn| {
            let tx = conn.transaction()?;
            for source in sources {
                let provider = provider_name(source.provider);
                let existing: Option<i64> = tx
                    .query_row(
                        "SELECT MAX(complete) FROM daily WHERE day = ?1 AND scope = ?2 AND provider = ?3",
                        params![day, source.scope, provider],
                        |row| row.get(0),
                    )
                    .optional()?
                    .flatten();
                // An incomplete scan never replaces a complete one of the same day.
                if existing == Some(1) && !source.complete {
                    continue;
                }
                tx.execute(
                    "DELETE FROM daily WHERE day = ?1 AND scope = ?2 AND provider = ?3",
                    params![day, source.scope, provider],
                )?;
                let mut insert = tx.prepare(
                    "INSERT INTO daily (day, scope, provider, project, scanned_at, conversations, bytes, complete)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?;
                let mut total = (0usize, 0u64);
                let mut by_key = BTreeMap::<String, (usize, u64)>::new();
                for (project, count, bytes) in &source.projects {
                    let slot = by_key.entry(project_key(project.as_deref())).or_default();
                    slot.0 += count;
                    slot.1 = slot.1.saturating_add(*bytes);
                    total.0 += count;
                    total.1 = total.1.saturating_add(*bytes);
                }
                by_key.insert(TOTAL.to_owned(), total);
                for (key, (count, bytes)) in by_key {
                    insert.execute(params![
                        day,
                        source.scope,
                        provider,
                        key,
                        scanned_at,
                        count as i64,
                        clamp(bytes),
                        source.complete
                    ])?;
                }
            }
            tx.commit()
        })
    }

    /// Daily rows of the given scopes from `first_day` on, as
    /// (day, provider, project key, bytes, complete).
    fn rows(&self, scopes: &[String], first_day: i64) -> Result<Vec<DailyRow>, String> {
        self.with(|conn| {
            let mut out = Vec::new();
            let mut stmt = conn.prepare(
                "SELECT day, provider, project, bytes, complete FROM daily
                 WHERE scope = ?1 AND day >= ?2 ORDER BY day",
            )?;
            for scope in scopes {
                let rows = stmt.query_map(params![scope, first_day], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, bool>(4)?,
                    ))
                })?;
                for row in rows {
                    let (day, provider, key, bytes, complete) = row?;
                    if let Some(provider) = parse_provider(&provider) {
                        out.push((day, provider, key, bytes.max(0) as u64, complete));
                    }
                }
            }
            Ok(out)
        })
    }

    pub fn clear_trends(&self) -> Result<(), String> {
        self.with(|conn| conn.execute("DELETE FROM daily", []).map(|_| ()))
    }

    /// Logs one cleanup job. Called once per job, where every kind of cleanup ends.
    pub fn record_run(
        &self,
        at: i64,
        trigger: Trigger,
        provider: Provider,
        report: &Report,
    ) -> Result<(), String> {
        let (kind, name, path) = match &report.backup {
            Some(Backup::Trash { name }) => (Some("trash"), Some(name.clone()), None),
            Some(Backup::Folder { path }) => (Some("folder"), None, Some(path.clone())),
            None => (None, None, None),
        };
        self.with(|conn| {
            conn.execute(
                "INSERT INTO runs (at, trigger, provider, deleted, failed, skipped, bytes, backup_kind, backup_name, backup_path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    at,
                    trigger.name(),
                    provider_name(provider),
                    report.deleted as i64,
                    report.failed.len() as i64,
                    report.skipped.len() as i64,
                    clamp(report.bytes),
                    kind,
                    name,
                    path
                ],
            )
            .map(|_| ())
        })
    }

    /// A page of logged runs, newest first.
    pub fn runs(&self, before: Option<i64>, limit: usize) -> Result<Vec<Run>, String> {
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, at, trigger, provider, deleted, failed, skipped, bytes, backup_kind, backup_name, backup_path
                 FROM runs WHERE id < ?1 ORDER BY id DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![before.unwrap_or(i64::MAX), limit as i64], |row| {
                let kind: Option<String> = row.get(8)?;
                let backup = match kind.as_deref() {
                    Some("trash") => Some(RunBackup::Trash {
                        name: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    }),
                    Some("folder") => Some(RunBackup::Folder),
                    _ => None,
                };
                Ok(Run {
                    id: row.get(0)?,
                    at: row.get(1)?,
                    trigger: row.get(2)?,
                    provider: row.get(3)?,
                    deleted: row.get::<_, i64>(4)? as usize,
                    failed: row.get::<_, i64>(5)? as usize,
                    skipped: row.get::<_, i64>(6)? as usize,
                    bytes: row.get::<_, i64>(7)?.max(0) as u64,
                    backup,
                })
            })?;
            rows.collect()
        })
    }

    /// The backup folder a run left outside the Trash, if it logged one.
    pub fn run_folder(&self, id: i64) -> Result<Option<String>, String> {
        self.with(|conn| {
            conn.query_row(
                "SELECT backup_path FROM runs WHERE id = ?1 AND backup_kind = 'folder'",
                params![id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map(Option::flatten)
        })
    }
}

pub const HISTORY_UNAVAILABLE: &str = "Storage history is unavailable.";

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
        conn.execute_batch(&format!(
            "BEGIN; {sql} PRAGMA user_version = {}; COMMIT;",
            index + 1
        ))?;
    }
    Ok(())
}

/// What started a cleanup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Manual,
    Rule,
    Schedule,
}

impl Trigger {
    fn name(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Rule => "rule",
            Self::Schedule => "schedule",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: i64,
    pub at: i64,
    pub trigger: String,
    pub provider: String,
    pub deleted: usize,
    pub failed: usize,
    pub skipped: usize,
    #[serde(serialize_with = "decimal_bytes")]
    pub bytes: u64,
    pub backup: Option<RunBackup>,
}

/// Where a run's backup is. A folder's path stays in Rust: the UI asks to open it by run ID.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunBackup {
    Trash { name: String },
    Folder,
}

// ---- Trends --------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayTotal {
    pub day: String,
    /// `None` when no scan recorded this day for every provider asked about.
    pub bytes: Option<String>,
    pub complete: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub from: String,
    pub to: String,
    /// Signed decimal byte difference, `to` minus `from`.
    pub bytes: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Growth {
    pub provider: Provider,
    /// The project key; `None` for a provider's total.
    pub key: Option<String>,
    /// The project path when the current snapshot still has it, `None` otherwise.
    pub project: Option<String>,
    pub unassigned: bool,
    /// Signed decimal byte difference over the period.
    pub bytes: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trends {
    pub days: Vec<DayTotal>,
    pub change: Option<Change>,
    pub providers: Vec<Growth>,
    pub projects: Vec<Growth>,
}

/// The difference between the first and last complete value of a series.
fn delta(series: &BTreeMap<i64, (u64, bool)>) -> Option<(i64, i64, i128)> {
    let complete: Vec<(&i64, &(u64, bool))> = series
        .iter()
        .filter(|(_, (_, complete))| *complete)
        .collect();
    let (first, last) = (complete.first()?, complete.last()?);
    (first.0 != last.0).then(|| {
        (
            *first.0,
            *last.0,
            i128::from(last.1.0) - i128::from(first.1.0),
        )
    })
}

/// Totals for the `days` UTC days ending on `today`, for the given scopes, optionally one
/// provider. `names` maps a project key to its path in the current snapshot.
pub fn trends(
    rows: &[DailyRow],
    providers: &[Provider],
    today: i64,
    days: i64,
    names: &HashMap<String, String>,
) -> Trends {
    let first = today - days + 1;
    // Per provider: day -> (bytes, complete).
    let mut totals = BTreeMap::<Provider, BTreeMap<i64, (u64, bool)>>::new();
    let mut projects = BTreeMap::<(Provider, String), BTreeMap<i64, (u64, bool)>>::new();
    for (day, provider, key, bytes, complete) in rows {
        if *day < first || *day > today || !providers.contains(provider) {
            continue;
        }
        if key == TOTAL {
            totals
                .entry(*provider)
                .or_default()
                .insert(*day, (*bytes, *complete));
        } else {
            projects
                .entry((*provider, key.clone()))
                .or_default()
                .insert(*day, (*bytes, *complete));
        }
    }
    let mut combined = BTreeMap::<i64, (u64, bool)>::new();
    let days_out = (first..=today)
        .map(|day| {
            let values: Vec<(u64, bool)> = providers
                .iter()
                .filter_map(|provider| totals.get(provider).and_then(|series| series.get(&day)))
                .copied()
                .collect();
            // A day missing for any provider is missing, never zero.
            if values.len() < providers.len() || values.is_empty() {
                return DayTotal {
                    day: day_label(day),
                    bytes: None,
                    complete: false,
                };
            }
            let bytes = values
                .iter()
                .fold(0u64, |sum, (bytes, _)| sum.saturating_add(*bytes));
            let complete = values.iter().all(|(_, complete)| *complete);
            combined.insert(day, (bytes, complete));
            DayTotal {
                day: day_label(day),
                bytes: Some(bytes.to_string()),
                complete,
            }
        })
        .collect();
    let change = delta(&combined).map(|(from, to, bytes)| Change {
        from: day_label(from),
        to: day_label(to),
        bytes: bytes.to_string(),
    });
    let mut provider_growth: Vec<(i128, Growth)> = totals
        .iter()
        .filter_map(|(provider, series)| {
            delta(series).map(|(_, _, bytes)| {
                (
                    bytes,
                    Growth {
                        provider: *provider,
                        key: None,
                        project: None,
                        unassigned: false,
                        bytes: bytes.to_string(),
                    },
                )
            })
        })
        .collect();
    provider_growth.sort_by_key(|growth| std::cmp::Reverse(growth.0));
    let mut project_growth: Vec<(i128, Growth)> = projects
        .iter()
        .filter_map(|((provider, key), series)| {
            delta(series).map(|(_, _, bytes)| {
                (
                    bytes,
                    Growth {
                        provider: *provider,
                        project: names.get(key).cloned(),
                        unassigned: key == UNASSIGNED,
                        key: Some(key.clone()),
                        bytes: bytes.to_string(),
                    },
                )
            })
        })
        .filter(|(bytes, _)| *bytes > 0)
        .collect();
    project_growth.sort_by_key(|growth| std::cmp::Reverse(growth.0));
    project_growth.truncate(5);
    Trends {
        days: days_out,
        change,
        providers: provider_growth
            .into_iter()
            .map(|(_, growth)| growth)
            .collect(),
        projects: project_growth
            .into_iter()
            .map(|(_, growth)| growth)
            .collect(),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

/// Trends for the last `days` days within the sources enabled now, optionally one provider.
pub fn trends_for(
    app: &AppHandle,
    days: u32,
    provider: Option<Provider>,
) -> Result<Trends, String> {
    let (_, sources) = app.state::<Store>().sources()?;
    let sources: Vec<Source> = sources
        .into_iter()
        .filter(|source| provider.is_none_or(|wanted| wanted == source.provider))
        .collect();
    let scopes: Vec<String> = sources.iter().map(scope_key).collect();
    let providers: Vec<Provider> = sources.iter().map(|source| source.provider).collect();
    let today = day_of(now());
    let rows = app
        .state::<History>()
        .rows(&scopes, today - i64::from(days) + 1)?;
    let names: HashMap<String, String> = app
        .state::<ScanState>()
        .projects()
        .into_iter()
        .map(|project| (project_key(Some(&project)), project))
        .collect();
    Ok(trends(&rows, &providers, today, i64::from(days), &names))
}

/// Daily totals and the largest growth over the last 7 or 30 days, within the current scope.
#[tauri::command]
pub async fn get_storage_history(
    app: AppHandle,
    days: u32,
    provider: Option<Provider>,
) -> Result<Trends, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        if !matches!(days, 7 | 30) {
            return Err("Choose 7 or 30 days.".to_owned());
        }
        trends_for(&app, days, provider)
    })
    .await
    .map_err(|_| AppError::from("Could not read storage history."))?
    .map_err(|error: String| AppError::from(error))
}

/// Deletes AgentTrim's own trend history. Sources, rules and snapshots are untouched.
#[tauri::command]
pub fn clear_storage_history(app: AppHandle) -> Result<(), AppError> {
    app.state::<History>()
        .clear_trends()
        .map_err(AppError::from)
}

/// One page of logged cleanups, newest first. `before` is the last ID of the previous page.
#[tauri::command]
pub fn list_cleanup_runs(app: AppHandle, before: Option<i64>) -> Result<Vec<Run>, AppError> {
    app.state::<History>()
        .runs(before, RUNS_PAGE)
        .map_err(AppError::from)
}

pub const RUNS_PAGE: usize = 25;
const BACKUP_GONE: &str = "That backup folder is no longer there.";

/// Whether `path` is a backup folder AgentTrim made: a real folder, directly inside its data
/// folder, named like one. A logged path is never opened on trust.
pub fn verified_backup(data_dir: &Path, path: &Path) -> Result<PathBuf, String> {
    let named = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("AgentTrim backup "))
        .is_some_and(|stamp| !stamp.is_empty() && stamp.bytes().all(|byte| byte.is_ascii_digit()));
    let inside = path.parent() == Some(data_dir);
    let folder = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    if named && inside && folder {
        Ok(path.to_path_buf())
    } else {
        Err(BACKUP_GONE.to_owned())
    }
}

/// Shows a logged run's backup folder in the file manager, after checking it is still one.
#[tauri::command]
pub fn reveal_cleanup_backup(app: AppHandle, run_id: i64) -> Result<(), AppError> {
    let logged = app
        .state::<History>()
        .run_folder(run_id)?
        .ok_or(BACKUP_GONE)?;
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| AppError::from(BACKUP_GONE))?;
    let path = verified_backup(&data_dir, Path::new(&logged))?;
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|_| AppError::from("Could not open the backup folder."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::Failure;

    const SCOPE: &str = "scope-a";

    fn totals(complete: bool, projects: &[(Option<&str>, u64)]) -> SourceTotals {
        SourceTotals {
            provider: Provider::Codex,
            scope: SCOPE.into(),
            complete,
            projects: projects
                .iter()
                .map(|(project, bytes)| (project.map(str::to_owned), 1, *bytes))
                .collect(),
        }
    }

    fn at(day: i64) -> i64 {
        day * DAY + 3600
    }

    #[test]
    fn days_are_utc_calendar_days_across_leap_years() {
        assert_eq!(day_label(0), "1970-01-01");
        assert_eq!(day_label(day_of(951_782_400)), "2000-02-29");
        assert_eq!(day_label(day_of(1_709_164_800)), "2024-02-29");
        assert_eq!(day_label(day_of(1_709_164_800) + 1), "2024-03-01");
        assert_eq!(day_label(day_of(1_735_689_599)), "2024-12-31");
        assert_eq!(day_label(day_of(1_735_689_600)), "2025-01-01");
        assert_eq!(day_of(-1), -1);
    }

    #[test]
    fn keys_are_stable_and_hide_names() {
        assert_eq!(project_key(Some("/work/a")), project_key(Some("/work/a")));
        assert_ne!(project_key(Some("/work/a")), project_key(Some("/work/b")));
        assert_eq!(project_key(None), UNASSIGNED);
        assert_eq!(stable_key(&[b"a"]), "089bc907b544c769");
        let source = |exclusions: Vec<&str>| Source {
            provider: Provider::Claude,
            root: PathBuf::from("/data/claude"),
            exclusions: exclusions.into_iter().map(PathBuf::from).collect(),
        };
        assert_eq!(
            scope_key(&source(vec!["a", "b"])),
            scope_key(&source(vec!["b", "a"]))
        );
        assert_ne!(scope_key(&source(vec![])), scope_key(&source(vec!["a"])));
    }

    #[test]
    fn a_new_database_migrates_once_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/history.sqlite");
        let history = History::open(&path);
        history
            .record_scan(at(100), &[totals(true, &[(Some("/w"), 10)])])
            .unwrap();
        drop(history);
        let reopened = History::open(&path);
        let rows = reopened.rows(&[SCOPE.into()], 0).unwrap();
        assert_eq!(rows.len(), 2);
        // Running the migrations again changes nothing.
        let conn = Connection::open(&path).unwrap();
        migrate(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
    }

    #[test]
    fn a_broken_database_turns_history_off_without_failing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite");
        std::fs::write(&path, b"not a database at all, just text").unwrap();
        let history = History::open(&path);
        assert_eq!(
            history
                .record_scan(at(1), &[totals(true, &[])])
                .unwrap_err(),
            HISTORY_UNAVAILABLE
        );
        assert!(history.rows(&[], 0).is_err());
    }

    #[test]
    fn the_same_day_keeps_the_latest_complete_scan() {
        let history = History::in_memory();
        history
            .record_scan(at(10), &[totals(true, &[(Some("/w"), 100)])])
            .unwrap();
        // A second complete scan the same day replaces, never adds.
        history
            .record_scan(at(10) + 60, &[totals(true, &[(Some("/w"), 150)])])
            .unwrap();
        // An incomplete one does not replace it.
        history
            .record_scan(at(10) + 120, &[totals(false, &[(Some("/w"), 1)])])
            .unwrap();
        let rows = history.rows(&[SCOPE.into()], 0).unwrap();
        let total: Vec<_> = rows.iter().filter(|row| row.2 == TOTAL).collect();
        assert_eq!(total.len(), 1);
        assert_eq!(total[0].3, 150);
        assert!(total[0].4);

        // A day with only an incomplete scan keeps it, marked incomplete.
        history
            .record_scan(at(11), &[totals(false, &[(None, 5)])])
            .unwrap();
        let rows = history.rows(&[SCOPE.into()], 11).unwrap();
        assert!(rows.iter().all(|row| !row.4));
        assert!(rows.iter().any(|row| row.2 == UNASSIGNED));
    }

    #[test]
    fn nothing_identifying_is_stored() {
        let history = History::in_memory();
        history
            .record_scan(
                at(5),
                &[totals(true, &[(Some("/Users/me/secret-project"), 1)])],
            )
            .unwrap();
        let dump: Vec<String> = history
            .with(|conn| {
                let mut stmt = conn.prepare("SELECT * FROM daily")?;
                let columns = stmt.column_count();
                let rows = stmt.query_map([], |row| {
                    Ok((0..columns)
                        .map(|index| format!("{:?}", row.get_ref(index).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })?;
                rows.collect()
            })
            .unwrap();
        assert!(!dump.is_empty());
        assert!(
            dump.iter()
                .all(|row| !row.contains("secret") && !row.contains('/'))
        );
    }

    fn row(day: i64, provider: Provider, key: &str, bytes: u64, complete: bool) -> DailyRow {
        (day, provider, key.to_owned(), bytes, complete)
    }

    #[test]
    fn trends_report_missing_days_and_growth_between_valid_points() {
        let key = project_key(Some("/w/a"));
        let gone = project_key(Some("/w/old"));
        let rows = vec![
            row(98, Provider::Codex, TOTAL, 100, true),
            row(98, Provider::Codex, &key, 60, true),
            row(98, Provider::Codex, &gone, 40, true),
            // Day 99 has no scan at all.
            row(100, Provider::Codex, TOTAL, 999, false),
            row(101, Provider::Codex, TOTAL, 80, true),
            row(101, Provider::Codex, &key, 70, true),
            row(101, Provider::Codex, &gone, 10, true),
        ];
        let names = HashMap::from([(key.clone(), "/w/a".to_owned())]);
        let trends = trends(&rows, &[Provider::Codex], 101, 7, &names);
        assert_eq!(trends.days.len(), 7);
        let by_day: HashMap<&str, &DayTotal> = trends
            .days
            .iter()
            .map(|day| (day.day.as_str(), day))
            .collect();
        assert_eq!(by_day[day_label(99).as_str()].bytes, None);
        assert!(!by_day[day_label(100).as_str()].complete);
        // Storage went down: 100 to 80, measured between complete days only.
        let change = trends.change.unwrap();
        assert_eq!(change.bytes, "-20");
        assert_eq!(change.from, day_label(98));
        assert_eq!(change.to, day_label(101));
        assert_eq!(trends.providers[0].bytes, "-20");
        // Only growing projects are listed; the shrinking one is not.
        assert_eq!(trends.projects.len(), 1);
        assert_eq!(trends.projects[0].project.as_deref(), Some("/w/a"));
        assert_eq!(trends.projects[0].bytes, "10");
    }

    #[test]
    fn a_single_day_or_a_missing_start_gives_no_change() {
        let rows = vec![row(101, Provider::Codex, TOTAL, 80, true)];
        let single = trends(&rows, &[Provider::Codex], 101, 30, &HashMap::new());
        assert_eq!(single.days.len(), 30);
        assert!(single.change.is_none());
        assert!(single.days[..29].iter().all(|day| day.bytes.is_none()));
        // Two providers: a day counts only when both were scanned.
        let rows = vec![
            row(100, Provider::Codex, TOTAL, 1, true),
            row(100, Provider::Claude, TOTAL, 2, true),
            row(101, Provider::Codex, TOTAL, 3, true),
        ];
        let both = trends(
            &rows,
            &[Provider::Codex, Provider::Claude],
            101,
            7,
            &HashMap::new(),
        );
        assert_eq!(both.days[5].bytes.as_deref(), Some("3"));
        assert_eq!(both.days[6].bytes, None);
    }

    #[test]
    fn only_real_backup_folders_are_revealed() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let good = data.join("AgentTrim backup 123");
        std::fs::create_dir_all(&good).unwrap();
        assert_eq!(verified_backup(&data, &good).unwrap(), good);
        // Gone, renamed, nested, outside, or a file: refused.
        assert!(verified_backup(&data, &data.join("AgentTrim backup 9")).is_err());
        let other = data.join("Documents");
        std::fs::create_dir_all(&other).unwrap();
        assert!(verified_backup(&data, &other).is_err());
        let nested = good.join("AgentTrim backup 1");
        std::fs::create_dir_all(&nested).unwrap();
        assert!(verified_backup(&data, &nested).is_err());
        let outside = dir.path().join("AgentTrim backup 5");
        std::fs::create_dir_all(&outside).unwrap();
        assert!(verified_backup(&data, &outside).is_err());
        let file = data.join("AgentTrim backup 7");
        std::fs::write(&file, b"x").unwrap();
        assert!(verified_backup(&data, &file).is_err());
        assert!(verified_backup(&data, &data.join("AgentTrim backup ")).is_err());
        #[cfg(unix)]
        {
            let link = data.join("AgentTrim backup 8");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(verified_backup(&data, &link).is_err());
        }
    }

    #[test]
    fn partial_runs_keep_counts_only_and_a_broken_log_is_reported() {
        let history = History::in_memory();
        let failure = |reason: &str| Failure {
            conversation_id: "c".into(),
            reason: reason.into(),
        };
        let report = Report {
            deleted: 1,
            bytes: 4,
            failed: vec![failure("codex said: secret transcript line")],
            skipped: vec![failure("excluded"), failure("excluded")],
            also_removed: Vec::new(),
            restored: Vec::new(),
            backup: None,
        };
        history
            .record_run(1, Trigger::Rule, Provider::Codex, &report)
            .unwrap();
        // Two runs with the same Trash name stay two entries.
        let trash = Report {
            backup: Some(Backup::Trash {
                name: "AgentTrim backup 1".into(),
            }),
            ..report.clone()
        };
        history
            .record_run(2, Trigger::Schedule, Provider::Claude, &trash)
            .unwrap();
        history
            .record_run(3, Trigger::Schedule, Provider::Claude, &trash)
            .unwrap();
        let runs = history.runs(None, 10).unwrap();
        assert_eq!(runs.len(), 3);
        let partial = &runs[2];
        assert_eq!(
            (partial.deleted, partial.failed, partial.skipped),
            (1, 1, 2)
        );
        assert!(partial.backup.is_none());
        // No reason text, no conversation ID: only counts are stored.
        let dump: String = history
            .with(|conn| {
                conn.query_row(
                    "SELECT group_concat(trigger || provider) FROM runs",
                    [],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert!(!dump.contains("secret"));
        let broken = History {
            conn: Mutex::new(None),
        };
        assert_eq!(
            broken
                .record_run(1, Trigger::Manual, Provider::Codex, &report)
                .unwrap_err(),
            HISTORY_UNAVAILABLE
        );
    }

    #[test]
    fn cleanup_runs_are_logged_and_paged() {
        let history = History::in_memory();
        let report = |deleted| Report {
            deleted,
            bytes: 10,
            failed: Vec::new(),
            skipped: Vec::new(),
            also_removed: Vec::new(),
            restored: Vec::new(),
            backup: Some(Backup::Folder {
                path: "/data/AgentTrim backup 1".into(),
            }),
        };
        for index in 0..3 {
            history
                .record_run(
                    index,
                    Trigger::Manual,
                    Provider::Claude,
                    &report(index as usize),
                )
                .unwrap();
        }
        history
            .record_run(
                9,
                Trigger::Schedule,
                Provider::Codex,
                &Report {
                    backup: Some(Backup::Trash {
                        name: "AgentTrim backup 9".into(),
                    }),
                    ..report(1)
                },
            )
            .unwrap();
        let first = history.runs(None, 2).unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].trigger, "schedule");
        assert!(matches!(first[0].backup, Some(RunBackup::Trash { .. })));
        assert!(matches!(first[1].backup, Some(RunBackup::Folder)));
        let rest = history.runs(Some(first[1].id), 10).unwrap();
        assert_eq!(rest.len(), 2);
        assert_eq!(
            history.run_folder(first[1].id).unwrap().as_deref(),
            Some("/data/AgentTrim backup 1")
        );
        assert_eq!(history.run_folder(first[0].id).unwrap(), None);
    }
}

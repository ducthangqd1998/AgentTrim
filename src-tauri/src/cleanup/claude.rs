//! Claude Code: finding the sessions a running Claude Code process has open.

use super::*;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClaudeSession {
    pid: u32,
    session_id: String,
}

/// Session IDs that a running Claude Code process has registered in `sessions/<pid>.json`.
/// A stale record whose process has exited does not count; a reused PID errs on the safe side.
pub(super) fn claude_open_sessions(root: &Path) -> HashSet<String> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let records: Vec<ClaudeSession> = fs::read_dir(root.join("sessions"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|item| item.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|item| fs::read(item.path()).ok())
        .filter(|data| data.len() <= 64 * 1024)
        .filter_map(|data| serde_json::from_slice(&data).ok())
        .collect();
    if records.is_empty() {
        return HashSet::new();
    }
    let Ok(mut system) = System::new() else {
        // Without a process list every registered session counts as open.
        return records
            .into_iter()
            .map(|record| record.session_id)
            .collect();
    };
    let pids: Vec<Pid> = records
        .iter()
        .map(|record| Pid::from_u32(record.pid))
        .collect();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    records
        .into_iter()
        .filter(|record| system.process(Pid::from_u32(record.pid)).is_some())
        .map(|record| record.session_id)
        .collect()
}

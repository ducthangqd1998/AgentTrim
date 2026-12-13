//! Errors as the UI receives them: a stable `code` to act on, a message to show, and whether
//! trying again unchanged can work. The UI never parses messages; `code` decides the action.
//!
//! Commands that can fail in a way the UI handles differently return `AppError`. Their
//! internals still use `String` errors; the messages below are the only ones with a code,
//! and every other message becomes `unknown`. Messages never carry transcript text or raw
//! provider output.

use serde::Serialize;

pub const PLAN_EXPIRED: &str = "This review is no longer current. Review the cleanup again.";
pub const PINS_UNCONFIRMED: &str =
    "This review includes pinned conversations. Confirm them, then review the cleanup again.";
pub const READ_ONLY: &str = "AgentTrim only measures this provider; it never deletes from it.";
pub const SNAPSHOT_REPLACED: &str = "This snapshot has been replaced. Scan again.";
pub const SNAPSHOT_RESTORED: &str =
    "These results are from an earlier session. Scan again before deleting.";
pub const SOURCES_CHANGED: &str = "Sources changed since this scan. Scan again before deleting.";
pub const SOURCE_DISABLED: &str = "This source is no longer enabled. Scan again before deleting.";
pub const CLEANUP_RUNNING: &str = "A cleanup is already running.";
pub const SCAN_RUNNING: &str = "Wait for the scan to finish.";
pub const SCAN_ALREADY_RUNNING: &str = "A scan is already running.";
pub const WAIT_FOR_CLEANUP: &str = "Wait for the cleanup to finish.";
pub const CODEX_RUNNING: &str =
    "Codex is running. Quit ChatGPT, the Codex app, and any Codex CLI session, then try again.";
pub const BACKUP_FOLDER_FAILED: &str = "Could not create a backup folder.";
pub const CODEX_REST_FAILED: &str = "Codex can delete other threads with the selected ones, and they could not all be backed up first, so nothing was deleted.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Code {
    /// The reviewed plan was used, replaced or outdated: review again.
    PlanExpired,
    /// The snapshot or the scanned sources changed: scan again.
    SourceChanged,
    /// A scan, a cleanup or the provider itself is busy: try again shortly.
    ProviderBusy,
    /// Nothing was deleted because the backup could not be made.
    BackupFailed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: Code,
    pub message: String,
    pub retryable: bool,
}

impl From<String> for AppError {
    fn from(message: String) -> Self {
        let code = match message.as_str() {
            PLAN_EXPIRED | PINS_UNCONFIRMED => Code::PlanExpired,
            SNAPSHOT_REPLACED | SNAPSHOT_RESTORED | SOURCES_CHANGED | SOURCE_DISABLED => {
                Code::SourceChanged
            }
            CLEANUP_RUNNING | SCAN_RUNNING | SCAN_ALREADY_RUNNING | WAIT_FOR_CLEANUP
            | CODEX_RUNNING => Code::ProviderBusy,
            BACKUP_FOLDER_FAILED | CODEX_REST_FAILED => Code::BackupFailed,
            _ => Code::Unknown,
        };
        Self {
            code,
            retryable: code == Code::ProviderBusy,
            message,
        }
    }
}

impl From<&str> for AppError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// One line of provider output, cut short and stripped of control characters, for a reason
/// shown in a report. Longer output is never passed on.
pub fn short_reason(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let clean: String = line
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    if clean.is_empty() {
        "unknown error".into()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same payloads the TypeScript tests read, so both sides agree on the shape.
    const SAMPLES: &str = include_str!("../../src/lib/ipc-error-samples.json");

    #[test]
    fn messages_map_to_the_payloads_the_ui_expects() {
        let samples: Vec<serde_json::Value> = serde_json::from_str(SAMPLES).unwrap();
        assert!(samples.len() >= 5);
        for sample in samples {
            let message = sample["message"].as_str().unwrap();
            let error = AppError::from(message);
            assert_eq!(serde_json::to_value(&error).unwrap(), sample, "{message}");
        }
    }

    #[test]
    fn provider_output_is_cut_to_one_short_line() {
        let long = format!("\n  first line\u{1b}[31m {}\nsecond line", "x".repeat(500));
        let reason = short_reason(&long);
        assert!(reason.starts_with("first line"));
        assert!(!reason.contains('\u{1b}'));
        assert!(reason.chars().count() <= 120);
        assert_eq!(short_reason(""), "unknown error");
    }
}

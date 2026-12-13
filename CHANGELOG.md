# Changelog

All notable changes to AgentTrim are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.0] - 2026-12-13

### Added

- **Storage history.** A local SQLite database in the app data folder records
  daily totals per source after each scan, plus a log of every cleanup job.
  It stores only numbers and hashed keys, never conversation text or paths.
  A new History view shows trends and past cleanups, can reveal a cleanup's
  backup, and can clear the history.
- **Cleanup suggestions.** Explained suggestions for old, archived, largest,
  unmatched and fast-growing conversations. Protected or unclear entries stay
  view-only and show a reason. Review opens a normal reviewed plan.
- **Pins.** Pin a conversation so rules and schedules never select it. A
  manual cleanup that includes pinned conversations needs a separate
  confirmation. A pinned Codex thread that Codex removes along with its parent
  is put back from the backup.
- **Rule simulator.** "Try a rule" in Settings shows what a draft rule would
  remove, the size before and after, and why the rest stays, before you save
  anything.
- **Gemini CLI (read-only).** Measures Gemini CLI sessions under
  `~/.gemini/tmp/` from file metadata without opening them. The source is off
  by default, and cleanup, rules, pins and the simulator are unavailable for
  it.
- Typed IPC errors: cleanup, rule and scan commands reject with
  `{ code, message, retryable }`, so the UI can keep a reviewed plan when a
  provider is only busy, or ask for a new review or scan when needed.
- Frontend tests with Vitest and a mocked Tauri bridge, run in CI.

### Changed

- Reviewed cleanup lists now live in Rust under a single-use plan ID. The UI
  confirms by ID, and a plan expires when the snapshot, scope or rules change,
  or when any pin changes.
- Scheduled cleanups skip providers whose scan is incomplete.
- Provider output in error reasons is cut to one short line, and backup errors
  no longer include OS error text.
- Internal refactors: the Rust cleanup, retention and scanner code and the
  frontend screens, hooks and IPC layer are split into smaller modules with
  tests. Behavior is unchanged.

### Fixed

- Conversations whose folder contains an excluded path are left out of
  previews and of manual, rule and scheduled cleanups, and are checked again
  before anything is written.
- Codex cleanup backs up every other affected rollout before `thread/delete`
  and reports threads that Codex removes along with the selection.
- The cleanup lock is released even when a cleanup fails part-way.

### Verification

- A test-only experiment restores a Claude Code cleanup from its backup on
  fake data and checks that nothing is overwritten and a partial failure rolls
  back. There is no Restore button yet. See
  [docs/verification.md](docs/verification.md) for what has and has not been
  checked on each OS and provider.

## [0.2.0]

See the [v0.2.0 release](https://github.com/ducthangqd1998/AgentTrim/releases/tag/v0.2.0).

## [0.1.0]

See the [v0.1.0 release](https://github.com/ducthangqd1998/AgentTrim/releases/tag/v0.1.0).

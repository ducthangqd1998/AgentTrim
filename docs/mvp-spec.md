# MVP technical specification

**Status: implemented as a preview.** Module paths, IPC commands, and resource limits describe the current build and may still change. See [provider research](research.md), [screen design](ux.md), and [verification criteria](verification.md).

## Scope

Users select a source, start a scan, and browse logical file sizes by provider, project, and conversation. They can sort by size or last modification and exclude paths. The scanner targets macOS, Windows, and Linux. The stack is Tauri 2, Rust, Preact, and TypeScript. The app keeps the current snapshot in memory, saves the last one to its cache folder for the next launch, and saves app settings locally. Cleanup and retention rules are described below; a persistent index and reclaim estimates beyond the Trash are future work.

| Source | Inventory | Project grouping |
| --- | --- | --- |
| Codex CLI local | Inventory recognized `.jsonl` and `.jsonl.zst` rollouts under `sessions/` and `archived_sessions/`. Plain and compressed siblings in the same directory share a conversation entry, with separate size contributions. | Use a valid absolute `cwd` from a recognized plain `session_meta` record. Compressed-only entries are unassigned. Subdirectories and worktrees can form separate groups. |
| Antigravity App local | Sum the conversation store files `conversations/<conversationId>.db` or `.pb`, with SQLite sidecars, from directory metadata without opening them. Add regular files in recognized `brain/<conversationId>/` directories, including in-scope transcripts and artifacts. | Experimental: use the first local `file://` folder in `workspace_uris` from `conversation_summaries.db`. Show the rest under `Unassigned`. Validate the match rate before treating this mapping as reliable. |
| Claude Code local | Sum `projects/<folder>/<sessionId>.jsonl`, regular files under `projects/<folder>/<sessionId>/` (subagents and tool results), and `file-history/<sessionId>/`, keyed by session ID. Skip `memory/` and any other non-session name. | Use a valid absolute `cwd` from the first complete transcript record that has one, within the first 256 KiB. A transcript that is being appended to is read if it is the same singly linked file and has not shrunk. A transcript without a usable record takes the label of another transcript in its folder. Orphaned file backups are unassigned. |

Treat `cwd` as a grouping label. Apply syntax normalization for the source OS without opening project directories or invoking Git. Group entries across providers only when they have the same verified path identity. Keep the native identity distinct from any lossy display representation.

## Architecture

```text
Preact UI
  | invoke for requests and paginated results
  | Channel for scan progress
  v
Tauri commands -> scan manager -> provider adapters -> rooted filesystem reader
                     |
                     +-> in-memory snapshot and aggregates
                     +-> AgentTrim settings directory
```

| Component | Responsibility | Proposed location |
| --- | --- | --- |
| Scanner core | Root confinement, file inventory, byte accounting, and typed errors. Testable without a WebView. | `src-tauri/scanner-core/` |
| Provider adapters | Recognize layouts, classify entries, and extract minimal metadata. | `src-tauri/scanner-core/src/adapters/` |
| Desktop app | Native picker, settings, scan lifecycle, IPC, and capabilities. | `src-tauri/src/`, `src-tauri/capabilities/`, `src-tauri/tauri.conf.json` |
| User interface | Source selection, scan state, filters, grouping, and detail pages. | `src/` |

## Scan lifecycle

1. Suggest a root from the process environment or home directory. For Codex, prefer a valid absolute `CODEX_HOME` over the default. Accept manual overrides through the native picker. Allow one enabled root per provider. Reject identical or overlapping roots, whole volumes, and the home directory itself.
2. On user request, record the settings revision and start one scan with a unique `scanId`. Run the filesystem work off the UI thread. Start with a single depth-first worker. Proposed bounds are 64 directory levels and 100,000 filesystem entries per source. Report a coverage limit when either bound is reached. Show observed counts without a percentage when the total is unknown.
3. Finish as `complete`, `partial`, `cancelled`, or `failed`. Publish a new snapshot for `complete` and for `partial` when usable results remain. Keep the previous snapshot and its timestamp after cancellation or failure. Flag it as stale when scan-affecting settings change. On restart, load settings and show the saved snapshot, then scan again in the background unless **Scan automatically** is off; it is on by default and also rescans when the window regains focus 15 minutes or more after the last scan. A saved snapshot is used only when it was written by the same AgentTrim version for the same enabled sources, roots, and exclusions. It holds conversation IDs, project paths, storage paths, sizes, and dates, never conversation content. It is display-only: cleanup and rule previews refuse it until a scan replaces it. AgentTrim does not watch provider folders, since running agents append to transcripts continuously.
4. Ignore progress from stale scan IDs. Check the settings revision again before publication. Query the finished snapshot with stable tie-breakers for sorting and pagination. Treat a source as empty only if its layout is recognized and contains no matching items. Skipped links and mounts, and credential or configuration files that are never counted, are reported in Settings but do not mark a scan `partial`, because they are skipped by design and hide no conversations.

A settings change that affects only appearance preserves the active scan and snapshot. Keep scan-scope revisions separate from theme and transparency preferences.

A snapshot reflects observations made during a scan interval. A file that a provider is writing can change size after it is measured.

## Data and IPC contracts

| Object | Fields and rules |
| --- | --- |
| Source | `sourceId`, `provider`, display path, `enabled`, `origin`, and discovery status. Rust issues source IDs. |
| Entry | `entryId`, `sourceId`, `kind`, `groupId` or `Unassigned`, `logicalBytes`, `modifiedAt`, `archiveState`, mapping status, and a shared-size flag when available. A conversation directory uses the latest mtime among its counted files. An Antigravity conversation instead uses `last_modified_time` from `conversation_summaries.db`, the time of its last step, because copying or migrating Antigravity's data rewrites file mtimes; its files' mtime is kept when a file changed after the database was last written, since that row may be stale. If none is available, mtime is unset. Infer archive state from the Codex layout and use `unknown` for Antigravity. |
| Snapshot | `scanId`, settings revision, start/end timestamps, coverage by source, total bytes, entry counts, and coverage issues. |
| Progress | Scan ID, phase, provider, observed count and bytes, and status code. Throttle updates in Rust. |
| Issue | Typed reasons such as missing root, permission denied, unsupported layout, changed file, invalid metadata, skipped link, cancellation, or resource limit. Aggregate counts and include only a bounded number of sanitized relative examples. |

Count the logical length of each in-scope regular file path. Assign each entry to one group so sums reconcile. Hardlinks can increase path-based totals relative to physical storage. Sparse allocation, compression, snapshots, and reflinks can also affect physical usage. Use `u64` for byte values in Rust and decimal strings across IPC. Report the total as **Logical size scanned**, with coverage status for missing or skipped data. [Rust file metadata](https://doc.rust-lang.org/std/fs/struct.Metadata.html#method.len)

| Proposed command | Input | Result |
| --- | --- | --- |
| `get_settings` | None | Current settings and discovery status. |
| `pick_source` | Provider enum | Native picker result as a Rust-managed candidate ID, or cancellation. |
| `save_settings` | Candidate ID for root changes, enabled flags, relative exclusions, and appearance preferences (`system`, `light`, or `dark`, plus a transparency toggle) | Scan-scope revision and current settings, or typed error. |
| `start_scan`, `cancel_scan` | Progress Channel for start, current `scanId` for cancel | Scan ID or cancellation status. |
| `get_snapshot`, `list_entries` | Snapshot ID, typed project/provider filter, sort, and page offset for entry queries | Aggregates or a page of up to 100 entries. |
| `plan_cleanup`, `run_cleanup` | `plan_cleanup`: snapshot ID, provider, project, and the chosen conversation IDs or all. `run_cleanup`: the `planId` it returned | A reviewed plan with a single-use `planId`, the size, the conversations kept by exclusions and any blocker; then the deleted count, bytes, failures, conversations skipped on purpose, other threads the provider removed, and backup location. |
| `plan_retention` | Snapshot ID, provider, and an optional project path | Totals for the Settings preview: what the provider's rule selects now, and how many an exclusion keeps. Confirms nothing. |
| `review_retention`, `run_retention` | `review_retention`: as `plan_retention`. `run_retention`: the `planId` it returned | The same plan, kept in Rust under a single-use `planId`; for a project, the list of conversations with size and date. Then the cleanup report. |
| `save_retention`, `save_project_rule`, `save_automation` | A provider policy, a project rule, or a schedule | The saved settings, or a typed error. |
| `run_auto_cleanup` | None | The result of a scheduled run, or nothing when none is due. |

While a cleanup runs, the backend emits `cleanup:progress` events (`done`, `total`, and the current conversation ID). The main window is granted only `event:allow-listen` and `event:allow-unlisten` for them.

Validate input sizes, IDs, permissions, and revision in Rust. Bind pages to a snapshot and their filters. Scope application commands to the main window with `AppManifest` and capabilities. Use a CSP and bundle UI assets locally. Keep shell, arbitrary filesystem and network access outside the WebView's privileges. Send only extracted fields from the Codex header across IPC. [Tauri IPC](https://v2.tauri.app/develop/calling-rust/) · [Tauri capabilities](https://v2.tauri.app/security/capabilities/)

## Filesystem safety and privacy

- Traverse relative to a validated root handle. On Linux, resolve with `RESOLVE_BENEATH`, `RESOLVE_NO_SYMLINKS`, and `RESOLVE_NO_XDEV`. On macOS, open each component with `O_NOFOLLOW` relative to its parent and compare device numbers. On Windows, open each component relative to its parent handle with `NtCreateFile` and `FILE_OPEN_REPARSE_POINT`, skip reparse points, and compare volume serial numbers. Check the file type and identity from handles before reading. Skip links, nested mounts, FIFOs, sockets, and devices. If the platform cannot enforce confinement, mark that source unsupported. Validate this behavior on real macOS and Windows installations, including junctions, OneDrive placeholders, and other reparse points. [Linux openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) · [Windows reparse points](https://learn.microsoft.com/windows/win32/fileio/reparse-point-operations)
- Inventory only approved subtrees. Skip known credential names, including `auth.json` and `.env` variants, as well as recognized provider configuration, databases, and database sidecars. Antigravity inventory uses filesystem metadata only. The experimental project mapping opens `conversation_summaries.db` through the validated file handle with SQLite `immutable=1`, so SQLite never resolves the provider path, takes locks, or touches `-wal` and `-shm` sidecars. Uncheckpointed WAL rows are not visible. A change to the file during the read discards the mapping. Record the logical size of recognized multiply linked Codex rollouts and leave them unassigned without opening their contents.
- For an eligible Codex rollout, read at most its first record, bounded by a proposed 64 KiB limit. Extract the required ID and `cwd` from a recognized `session_meta`. A missing, invalid, oversized, or changing header yields an `Unassigned` entry when the file size can be measured. Validate this cap against test profiles before implementation.
- Validate exclusions as relative path components. Reject absolute paths and parent traversal. Check cancellation between I/O steps and before snapshot publication. Request worker cancellation on app exit. The scanner uses read-only provider access and creates app files only under its own data directory.
- Version settings and save them atomically. If settings cannot be read, surface the error and prompt the user to review sources before scanning. Log typed errors, counts, and scan IDs. Keep raw provider records out of logs and IPC.

## Cleanup

Cleanup deletes conversations from one project group of the current snapshot: the selected conversations, or all of them. AgentTrim never edits a provider database itself.

- **Codex.** Start `codex app-server` with `CODEX_HOME` set to the source root, then send `initialize`, `initialized`, and `thread/delete` requests. Requests are written in batches of 16 before their answers are read, which hides the round trip while progress is still reported per conversation. The server removes the rollout and its state records together, and also removes a thread's spawned descendants, so a later request for one of those is refused as "no rollout found"; AgentTrim counts that as deleted when the files are gone. Because descendants need not be selected, and their parent links are not yet verified in a test profile ([research](research.md#codex-thread-deletion-scope)), AgentTrim hard-links every other rollout in `sessions/` and `archived_sessions/` into the backup before the first request (copying at most 2 GiB when hard links fail). If that backup fails, nothing is deleted. Afterwards it keeps the backup of each rollout Codex removed and reports their thread IDs, and drops the links to the rest. Each thread ID is requested and counted once, even when it has both an active and an archived file. If the server stops answering, the rest of the batch is reported as failed and no further requests are sent. Refuse while another Codex app server is running, so only one process writes the state database. Find `codex` on `PATH`, in the usual install folders, or inside the ChatGPT app bundle.
- **Antigravity.** Run `agy --app_data_dir=<root relative to ~/.gemini> conversations clean --yes <id>` for each conversation that has a store file. The CLI removes the store file, annotations, presence lock, and summary row, but keeps `brain/<id>/`. AgentTrim then moves that folder into the backup. A `brain/` folder without a store file is unknown to Antigravity and is moved directly. Roots outside `~/.gemini` are not supported.
- **Claude Code.** Claude Code keeps no index and finds sessions from their files, so AgentTrim moves the session's paths into the backup folder itself: the transcript first, then its folder and file backups. A session listed in `sessions/<pid>.json` with a running process is skipped. Putting the files back restores the session in `claude --resume`.
- **Backup and undo.** Before the provider deletes anything, hard-link or copy each affected file into a backup folder that keeps paths relative to the source root, then move the folder to the Trash. Codex and Antigravity rebuild their index from restored files: Codex lists a rollout placed back in `sessions/`, and Antigravity lists a store file placed back in `conversations/`. Space is freed when the user empties the Trash.
- **Exclusions.** An exclusion is a path relative to the source root that the scan neither reads nor counts. Cleanup never moves or deletes anything under one. When acting on a conversation would reach an excluded path, as moving a Claude Code session folder or an Antigravity `brain/<id>/` folder that contains one would, the whole conversation is left out: it is never split. Paths are compared by component, so excluding `a/excluded` does not cover `a/excluded-old`. The review counts these conversations separately and leaves their bytes out of the total; when every selected conversation is excluded, Delete is disabled. Manual cleanups, rules, and scheduled runs share this check, and execution repeats it before writing.
- **Reviewed plans.** A review computes the list once and keeps it in Rust under a `planId`; the dialog sends only that ID. Confirming takes the plan out, so it runs at most once, and only while the snapshot, the scanned sources, and for a rule the rules revision are still the ones it was made with. A new snapshot drops every plan; saving a provider or project rule drops rule plans. Execution can only narrow the list: a rule plan keeps only conversations the rule still selects, and every conversation is checked again as below. Anything else asks for a new review.
- **Checks.** Accept only conversations from the current snapshot whose settings revision is still current and whose IDs are UUIDs. Keep every path inside the source root, and refuse a path whose folders now include a link, which the scan never follows. Refuse a conversation none of whose files remain, as after an earlier cleanup, and one with any file modified after its scan began, since it may be in use again. No scan runs during a cleanup. A provider tool that does not finish within 60 seconds is stopped. After the provider returns, confirm that its files are gone, and report any conversation it kept. A backup copy is dropped only while its original is still in place, so files a provider removed before failing stay in the backup. Rescan when the cleanup ends.

The ignored tests in `src-tauri/src/cleanup.rs` run the real `codex` and `agy` binaries against throwaway data. The Antigravity test needs `AGENTTRIM_AGY_SAMPLE` set to a copy of a conversation `.db` file, and keeps its backup on the same volume as the data, because across volumes files go straight to the Trash.

## Cleanup rules

A rule selects conversations from one provider in the current snapshot; applying it runs the cleanup above on exactly those conversations. The design follows `journald` (an age limit and a size limit side by side) and Windows Storage Sense (a limit per kind of data, off by default), with the safeguards of `restic forget` (a preview, and no action on an empty rule).

- **Limits.** Delete conversations not modified for a number of days, then, oldest first, until the provider uses at most a size limit. Either limit can be off; with both off the rule selects nothing.
- **Project exceptions.** A project can override its provider's rule: **Always keep**, or **Delete after** its own age in place of the provider's age limit. An exception is keyed by the project path, so it covers that project under every provider, even one without a rule; the project's detail view says which other providers it reaches. The size limit stays per provider and still counts projects with their own age. Settings lists every exception, marks those the last scan did not find, and can return each to the provider's rule.
- **Safeguards.** Never select a conversation in a kept project, one of the three newest conversations of its project, a conversation modified in the last 24 hours, or one without a modification time. If these keep a provider above its size limit, the preview says so. Reviewing from a project's page limits both the preview and the deletion to that project.
- **Schedule.** Off by default. A scheduled run skips a provider whose fresh scan is incomplete (not recognized, a read error, the file or depth limit, or any issue code AgentTrim does not know) and reports why; label-only codes (`unavailableProjectMetadata`, `skippedSensitiveName`, `skippedLinkOrMount`) do not count. When any project is set to **Always keep**, a scheduled run never selects conversations without a project, since one may belong to it; they still count toward the size limit. When turned on, rules also run once when AgentTrim opens (if a rule exists and the free-space condition holds at that first check; otherwise not until the next launch), or at most once a day while it is open, optionally only while a source's volume has less free space than a chosen threshold. The app asks the backend on launch and every 15 minutes; the backend decides whether a run is due, scans only the sources that have a rule (every source, once a project has its own age), applies each rule to that fresh scan, and saves the time and result. A provider whose cleanup is blocked, for example by a running Codex app server, is skipped and reported. There is no background service: nothing runs while AgentTrim is closed.
- **No silent deletion.** A rule runs only when the user reviews and applies it, or on the schedule the user turned on. Every automatic run is reported in the window and in Settings, and leaves a backup in the Trash. The review lists the affected projects, the reclaimed size, and any blocker. Claude Code deletes its own sessions after `cleanupPeriodDays` (30 by default); the Claude Code rule shows that value and notes when its age limit has no effect.
- **Storage.** Rules are saved with the settings and do not change the scan scope. Project exceptions are stored by path, at most 512. The selection logic is unit-tested in `src-tauri/src/retention.rs`. The Claude Code move and open-session check are covered by a regular unit test.


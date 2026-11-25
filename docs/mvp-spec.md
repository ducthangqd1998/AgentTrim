# MVP technical specification

**Status: proposed.** Module paths, IPC commands, and resource limits are design targets. See [provider research](research.md), [screen design](ux.md), and [verification criteria](verification.md).

## Scope

Users select a source, start a scan, and browse logical file sizes by provider, project, and conversation. They can sort by size or last modification and exclude paths. Linux is the first validation target. The planned stack is Tauri 2, Rust, Preact, and TypeScript. The first version keeps snapshots in memory and saves app settings locally. Future phases cover a persistent index, reclaim estimates, cleanup, and retention policies.

| Source | Inventory | Project grouping |
| --- | --- | --- |
| Codex CLI local | Inventory recognized `.jsonl` and `.jsonl.zst` rollouts under `sessions/` and `archived_sessions/`. Plain and compressed siblings in the same directory share a conversation entry, with separate size contributions. | Use a valid absolute `cwd` from a recognized plain `session_meta` record. Compressed-only entries are unassigned. Subdirectories and worktrees can form separate groups. |
| Antigravity App local | Sum regular files in recognized `brain/<conversationId>/` directories, including in-scope transcripts and artifacts. | Show the conversation ID under `Unassigned` until a reliable historical mapping source is validated. |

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
3. Finish as `complete`, `partial`, `cancelled`, or `failed`. Publish a new snapshot for `complete` and for `partial` when usable results remain. Keep the previous snapshot and its timestamp after cancellation or failure. Flag it as stale when scan-affecting settings change. On restart, load settings and wait for a scan request.
4. Ignore progress from stale scan IDs. Check the settings revision again before publication. Query the finished snapshot with stable tie-breakers for sorting and pagination. Treat a source as empty only if its layout is recognized and contains no matching items.

A settings change that affects only appearance preserves the active scan and snapshot. Keep scan-scope revisions separate from theme and transparency preferences.

A snapshot reflects observations made during a scan interval. A file that a provider is writing can change size after it is measured.

## Data and IPC contracts

| Object | Fields and rules |
| --- | --- |
| Source | `sourceId`, `provider`, display path, `enabled`, `origin`, and discovery status. Rust issues source IDs. |
| Entry | `entryId`, `sourceId`, `kind`, `groupId` or `Unassigned`, `logicalBytes`, `modifiedAt`, `archiveState`, mapping status, and a shared-size flag when available. A conversation directory uses the latest mtime among its counted files. If none is available, mtime is unset. Infer archive state from the Codex layout and use `unknown` for Antigravity. |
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

Validate input sizes, IDs, permissions, and revision in Rust. Bind pages to a snapshot and their filters. Scope application commands to the main window with `AppManifest` and capabilities. Use a CSP and bundle UI assets locally. Keep shell, arbitrary filesystem and network access outside the WebView's privileges. Send only extracted fields from the Codex header across IPC. [Tauri IPC](https://v2.tauri.app/develop/calling-rust/) · [Tauri capabilities](https://v2.tauri.app/security/capabilities/)

## Filesystem safety and privacy

- Traverse relative to a validated root handle. On Linux, prefer resolution with `RESOLVE_BENEATH`, `RESOLVE_NO_SYMLINKS`, and `RESOLVE_NO_XDEV` semantics. Check the file type and identity from handles before reading. Skip links, nested mounts, FIFOs, sockets, and devices. If the platform cannot enforce confinement, mark that source unsupported. Validate equivalent behavior on macOS and Windows, including junctions and reparse points. [Linux openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) · [Windows reparse points](https://learn.microsoft.com/windows/win32/fileio/reparse-point-operations)
- Inventory only approved subtrees. Skip known credential names, including `auth.json` and `.env` variants, as well as recognized provider configuration, databases, and database sidecars. Antigravity uses filesystem metadata only. Record the logical size of recognized multiply linked Codex rollouts and leave them unassigned without opening their contents.
- For an eligible Codex rollout, read at most its first record, bounded by a proposed 64 KiB limit. Extract the required ID and `cwd` from a recognized `session_meta`. A missing, invalid, oversized, or changing header yields an `Unassigned` entry when the file size can be measured. Validate this cap against test profiles before implementation.
- Validate exclusions as relative path components. Reject absolute paths and parent traversal. Check cancellation between I/O steps and before snapshot publication. Request worker cancellation on app exit. The scanner uses read-only provider access and creates app files only under its own data directory.
- Version settings and save them atomically. If settings cannot be read, surface the error and prompt the user to review sources before scanning. Log typed errors, counts, and scan IDs. Keep raw provider records out of logs and IPC.

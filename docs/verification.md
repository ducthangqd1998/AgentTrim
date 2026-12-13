# Verification and acceptance criteria

**Status: partly implemented.** The scanner, cleanup, and retention behavior below is covered by automated tests that CI runs (`cargo test --workspace`, plus ignored integration tests that run the real `codex` and `agy` binaries). Real-installation validation, the UI checks in D5, and macOS and Windows support claims are still manual. See [provider research](research.md), the [technical specification](mvp-spec.md), and the [screen design](ux.md).

## Before implementation

- **R1.** Confirm the Linux-first scope, in-memory snapshot, provider capabilities, and Phase 2 cleanup boundary.
- **R2.** Complete a [sanitized layout manifest](research.md#validate-layouts-before-implementation) for each provider. Record OS, provider version, upstream revision when available, observed layout, and unresolved cases. Confirm fallback behavior for missing metadata.
- **R3.** Walk through the screen flows and review the IPC contract. Agree on wording, navigation, and expected outcomes using synthetic data.

## Implementation checks

| ID | Acceptance criterion | Evidence |
| --- | --- | --- |
| D1 | The Linux development app opens Projects and Settings and waits for a user scan request. | Run the Tauri development build against a test root. Confirm no scanning I/O before selecting **Scan now**. |
| D2 | Both adapters report the correct bytes, archive state, and project grouping. | Compare file, group, provider, and overall totals with the fixture below. Verify Codex grouping by `cwd` and Antigravity identification under `Unassigned`. |
| D3 | The scanner confines filesystem access and preserves provider files during concurrent layout changes. | Test an external sentinel, links, special files, sensitive filenames, permission errors, and a concurrent rename. Observe content opens and compare the test tree before and after, allowing for OS-managed atime changes. |
| D4 | Cancel, partial results, snapshot lookup, sorting, and pagination behave consistently. | Test cancellation before publication, settings changes during a scan, stale IDs, and size or mtime ties. Verify that restart loads settings and waits for a scan request. |
| D5 | A keyboard user can complete the walkthroughs and identify the scope of displayed values. Appearance stays legible in every supported material and theme. | Exercise UI states at 375 and 1280 px in Light and Dark. Compare glass and opaque modes on the target WebView. Check focus, contrast, forced colors, 200% zoom, and reduced motion. Change the OS theme with System selected, then verify explicit theme and transparency choices persist after restart. Confirm appearance changes preserve an active scan and snapshot. |
| D6 | Support claims match the tested provider and OS combinations. | Record versions, environment, fixture output, and smoke-test results. Before claiming macOS or Windows support, verify D1–D5 on the corresponding platform. Track Windows native and WSL separately. |

## Reference fixture

The values below are logical bytes. Rollout lengths include the synthetic header and sample records.

| Source | Case | Group | Entries | Bytes |
| --- | --- | --- | ---: | ---: |
| Codex | Current rollout with a valid `cwd` | `atlas` | 1 | 192 |
| Codex | Archived rollout with the same `cwd` | `atlas` | 1 | 256 |
| Codex | Malformed header with measurable length | `Unassigned` | 1 | 64 |
| Antigravity App | One conversation with a 120-byte transcript and a 40-byte artifact | `Unassigned` | 1 | 160 |
| Both | Codex 512 bytes and Antigravity 160 bytes | All groups | 4 | 672 |

Add variants for missing roots, empty or oversized headers, matching timestamps, duplicate IDs, disappearing files, overlapping roots, symlinks, hardlinks, non-UTF-8 Unix paths, and explicit exclusions. Add a FIFO and rename race with an external sentinel to test confinement and completion. Verify directory depth and entry count limits using reduced test caps. On Windows, cover junctions and reparse points. Excluded and out-of-scope paths contribute zero bytes to the reported sum.

## Integration and measurement

- Use a small fixture for correctness. A proposed 10,000-file fixture provides a first performance baseline. Record elapsed time, peak RSS, time to first progress, cancel latency, hardware, and filesystem before setting performance targets.
- In the final integration pass, compare all views against the fixture, confirm provider data is intact, and review Tauri capabilities and CSP. If a provider layout differs, narrow the support claim or disable the affected adapter for that combination.
- Run the build and fixture checks documented in the [README](../README.md#development-preview). Profile-based provider validation is still pending. Review results per OS before expanding support claims.

## Pagination cost

Measured on 2026-12-13 on an Apple M1 Pro with 16 GiB of memory, macOS 26 (Darwin 25.6), release build. Rerun with:

```sh
cargo test --release --manifest-path src-tauri/Cargo.toml --bin agenttrim -- --ignored --nocapture pagination_cost
```

The fixture is generated in memory (`scan::tests::synthetic`): half the entries in one large group, the rest spread over 500 small groups, with seven sizes and thirteen dates repeated, so the sort falls back to ID and path. Each time is the mean of 20 calls to `scan::page`, which runs while `list_entries` holds the snapshot mutex, so the mutex hold time is the same figure.

| Snapshot | Group | Rows | First page | Last page |
| --- | --- | ---: | ---: | ---: |
| 10,000 entries | large | 5,000 | 0.32 ms | 0.34 ms |
| 10,000 entries | small | 20 | 0.015 ms | 0.015 ms |
| 100,000 entries | large | 50,000 | 10.1 ms | 12.4 ms |
| 100,000 entries | small | 200 | 0.28 ms | 0.25 ms |

Extra memory per call is one pointer per matching entry (about 400 KB for 50,000 rows) plus the 100 cloned rows of the page. `scan::tests::pages_are_stable_complete_and_bounded` checks that pages hold at most 100 rows, never repeat or skip an entry, keep their order across calls, and that an offset past the end returns an empty last page.

**Decision.** Keep the current approach. The scanner stops at 100,000 entries per source, and the worst case above stays near 12 ms, below what a user notices when opening a project. An immutable `Arc` snapshot or per-group index would add invalidation on every snapshot change for no visible gain. Revisit if a profile on slower hardware shows pages above 50 ms.

## Restore experiment

There is no Restore button. This experiment checks whether a cleanup could be undone from its backup, starting with Claude Code. It runs on fake data in temporary folders: `cargo test --manifest-path src-tauri/Cargo.toml restore_experiment` (`src-tauri/src/cleanup/restore_experiment.rs`).

**Procedure under test.** Copy every file of the backup's `claude/` folder back to the same relative path under the source root, only if the root still has a `projects` folder, every path the cleanup removed is in the backup, and no target exists. On a failure part-way, remove the files and empty folders written so far. The backup is never changed.

**Repeatable steps.** Build a Claude Code root with one session (transcript, a subagent transcript, a tool result and file history) plus another session and project memory. Record a manifest of every file (relative path, size, content hash). Scan it with the real scanner, run the real Claude Code cleanup steps on the session into a staging folder, restore, and compare.

| Check | Result |
| --- | --- |
| Manifest after restore equals the manifest before cleanup (transcript, subagent, tool result, file history) | Pass |
| The other session and memory are untouched by cleanup and restore | Pass |
| AgentTrim's scanner reads the restored session with the same ID, project, size and paths | Pass |
| A target that exists again (for example a newer transcript with the same ID) is never overwritten; nothing is restored | Pass |
| A backup missing one of the removed paths restores nothing | Pass |
| A root without `projects` (changed or wrong root) restores nothing | Pass |
| A write failure part-way removes the files and folders written; the backup is unchanged | Pass (Unix; uses folder permissions) |

| OS / provider | Claude Code | Codex | Antigravity |
| --- | --- | --- | --- |
| macOS 26 (Apple silicon) | Files: verified by the tests above. Claude Code itself resuming the restored session: not verified. | Not verified. Codex also removes its thread index entry; putting rollouts back may not make the thread list again (see [Codex thread deletion scope](research.md#codex-thread-deletion-scope)). | Not verified. `agy conversations clean` may remove more than the files backed up. |
| Windows | Not run | Not run | Not run |
| Linux | Not run | Not run | Not run |

Until a combination is verified end to end, including the provider opening the restored conversation, the app only says where the backup is (History > Cleanup history).

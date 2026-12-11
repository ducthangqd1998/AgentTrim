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

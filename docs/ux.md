# Desktop screen design

**Status: proposed.** The wireframe uses synthetic data. See [DESIGN.md](../DESIGN.md) for the macOS-inspired visual system, [the technical specification](mvp-spec.md) for app behavior, and [acceptance criteria](verification.md) for validation.

## Main flow

1. On first launch, show suggested sources and their status. Offer **Scan now** if a source is ready, or **Choose source** to open Settings and the native picker.
2. Keep the current page visible during a scan. Show the provider, items observed, and **Cancel scan**. Label any previous snapshot with its timestamp.
3. Publish the logical size scanned, the Projects list, and an **Unassigned** row for providers with unknown project ownership. Users can open a project or unassigned group and return with their filters intact.
4. Report incomplete coverage with the reason and a link to the affected source in Settings. After cancellation, return focus to the scan action and preserve the previous snapshot if available.

## Projects

```text
┌─ Native window chrome ──────────────────────────────────────────────────────┐
│ AgentTrim       │ Projects                                    [Scan again]   │
│                 ├────────────────────────────────────────────────────────────┤
│ ▸ Projects      │ 1.25 GiB logical size scanned           Scanned at 14:20  │
│   Settings      │ Codex 896 MiB       Antigravity App 384 MiB                │
│                 │                                                            │
│                 │ [Find a project…] [All providers ▾] [Largest first ▾]     │
│                 │ Project            Provider            Items        Size   │
│                 │ atlas              Codex                  12     640 MiB   │
│                 │ Unassigned         Antigravity App         9     384 MiB   │
│                 │ station            Codex                   5     256 MiB   │
└─────────────────┴────────────────────────────────────────────────────────────┘
```

- The summary describes the published snapshot. Show the number of matching entries when filters are active. Search by project name or display path and sort by size or last modification. Default to largest first and right-align numeric columns with tabular figures.
- Keep **Unassigned** rows separate by provider and explain why they appear. In the detail view, show the provider, group path when available, conversation ID, last modification, logical size, and archive state if known. Use relative storage paths and let users expand long labels. Keep transcript content outside the view.
- Use the same list layout for one entry. Offer **Clear filters** when a filter matches nothing. Surface an empty source separately from a failed or unsupported source.

## Settings

Use matching controls for both sources. Show the provider, validation state, path origin, and current path. Provide **Change folder**, an enable toggle, and a field for relative exclusions with a nearby example and inline error messages. A successful save confirms the change and prompts a rescan when scope changes.

The **Appearance** section offers **System**, **Light**, and **Dark**, with **System** selected on first launch. A **Transparency** toggle lets users use opaque chrome in any theme. Appearance changes apply immediately, persist across restarts, and leave scan status and results visible.

MVP navigation contains **Projects** and **Settings**. The Cleanup screen is planned for Phase 2.

## States

| State | Presentation and action |
| --- | --- |
| Ready to scan | Show a source summary and the primary action. Withhold the total until a snapshot exists. |
| Scanning | Show the provider and items observed. Use indeterminate progress while the total is unknown. |
| Complete | Show the total, timestamp, and results or a source-empty state. |
| Partial | Mark coverage and explain how to review the affected source or scan again. |
| Cancelled or failed | Preserve the old timestamp and results if available. Offer **Scan again** or **Review sources**, based on the cause. |
| Unsupported layout | Show the provider, reason, and path review action. |

## Visual and accessibility requirements

Use the shell, glass treatment, and paired tokens in [DESIGN.md](../DESIGN.md). Tables and fields sit on opaque content surfaces in both themes. At narrow widths, move primary navigation above the content and retain the table's reading order in the two-line layout.

Support keyboard focus, labeled controls, text alongside status colors, and announcements for completion and errors. Throttle progress announcements. Verify focus visibility, contrast on actual composited surfaces, 200% zoom, forced colors, reduced transparency, both themes, and long paths on the first WebView build. [WCAG 2.2](https://www.w3.org/TR/WCAG22/)

## Walkthroughs

| Task | Expected result |
| --- | --- |
| Find the largest item | Start a scan, identify the provider and largest group, and open its detail view. |
| Understand an unassigned conversation | Find an Antigravity conversation, explain why its project is unknown, and identify its logical size. |
| Recover from cancellation or incomplete coverage | Distinguish the earlier snapshot from partial results, then locate the retry or source settings. |

The wireframes are text drafts. Rendered review and walkthrough testing are pending the first build.

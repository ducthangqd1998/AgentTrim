# Desktop screen design

**Status: implemented as a preview.** The wireframe uses synthetic data. See [DESIGN.md](../DESIGN.md) for the macOS-inspired visual system, [the technical specification](mvp-spec.md) for app behavior, and [acceptance criteria](verification.md) for validation.

## Main flow

1. On first launch, show suggested sources and their status. Offer **Scan now** if a source is ready, or **Choose source** to open Settings and the native picker.
2. Keep the current page visible during a scan. Show the provider, items observed, and **Cancel scan**. Label any previous snapshot with its timestamp.
   On later launches, show the last saved results at once, captioned "Last scanned …", and scan again in the background. Delete and rule previews stay unavailable until that scan finishes. A **Scan automatically** switch below the storage locations turns this and the 15-minute refresh on focus off.
3. Publish the logical size scanned, the Projects list, and an **Unassigned** row for providers with unknown project ownership. Users can open a project or unassigned group and return with their filters intact.
4. Report incomplete coverage with the reason and a link to the affected source in Settings. After cancellation, return focus to the scan action and preserve the previous snapshot if available.

## Projects

```text
┌─ Native window chrome ──────────────────────────────────────────────────────┐
│ AgentTrim       │ Projects                                    [Scan again]   │
│                 ├────────────────────────────────────────────────────────────┤
│ ▸ Projects      │ 1.5 GiB logical size scanned            Scanned at 14:20  │
│   Settings      │ Codex 896 MiB  Antigravity App 384 MiB  Claude Code 256 MiB│
│                 │                                                            │
│                 │ [Find a project…] [All providers ▾] [Largest first ▾]     │
│                 │ Project            Provider            Items        Size   │
│                 │ atlas              Codex                  12     640 MiB   │
│                 │ Unassigned         Antigravity App         9     384 MiB   │
│                 │ atlas              Claude Code             7     256 MiB   │
└─────────────────┴────────────────────────────────────────────────────────────┘
```

- The summary describes the published snapshot. Show the number of matching entries when filters are active. Search by project name or display path and sort by size or last modification. Default to largest first and right-align numeric columns with tabular figures.
- Keep **Unassigned** rows separate by provider and explain why they appear. In the detail view, show the provider, group path when available, conversation ID, last modification, logical size, and archive state if known. Use relative storage paths and let users expand long labels. Keep transcript content outside the view.
- Use the same list layout for one entry. When a filter or search matches nothing, show a centered empty state with the active filters as chips and **Clear filters**. When the chosen provider has no conversations at all, say it is empty ("Codex is empty", with the provider's logo and **Show all providers**) instead of reporting a filter mismatch, and show "Empty" in the section header. Surface an empty source separately from a failed or unsupported source.

## Settings

List the sources in one grouped list, as in macOS System Settings: one row per provider with its icon, name, shortened folder, an **Options** disclosure, and an enable switch. The switch and **Change…** apply at once. **Options** reveals the full folder path and the relative exclusions, which apply with **Save** and show **Cancel** while edited. A row shows a status line only for an exception: excluded from scans, not scanned yet, or an incomplete or unreadable last scan. One note under the list says scans are read-only and how exclusions match. When a change moves the scan scope, the row prompts a rescan. Skipped links, mounts, and credential files are not listed as problems.

**Cleanup rules** follow in the same grouped style: one row per provider with **Delete after** (Never, 7 days to 1 year) and **Size limit** (No limit, 1 to 100 GiB) menus that apply at once. Below them a live preview reads "212 conversations · 238 MiB · 1 project" in a highlighted strip with **Review…**, which opens the destructive sheet listing the affected projects and the safeguards. A provider with nothing to delete shows no preview line. A last **Run rules** row chooses when rules run on their own (Only when I apply them, When AgentTrim opens, Daily while open) and, once on, an optional free-space condition. It shows the last automatic run and what it deleted or skipped. An automatic run reports its result in the window's status strip, then rescans. A project's conversation bar has a **Cleanup** menu beside the sort menu: **Follow rules (30 days)**, which names the provider's limit it inherits, **Always keep**, or **Delete after** 7 days to 1 year. When the project has its own age, or its provider has a rule, **Review…** beside the menu opens the same sheet for that project alone, listing its conversations with size and date. Once a project has its own rule, the line under its path names the other providers it also reaches. The detail header shows each fact once: the provider icon and project name, the path, the size, and its share of scanned storage; the conversation count sits in the conversation bar and the toolbar holds only the way back to Overview. A **Project exceptions** row in Settings counts them and expands to a list where each can be changed or returned to the rules; projects missing from the last scan are marked.

The **Appearance** section offers **System**, **Light**, and **Dark**, with **System** selected on first launch. A **Transparency** toggle lets users use opaque chrome in any theme. Appearance changes apply immediately, persist across restarts, and leave scan status and results visible.

MVP navigation contains **Projects** and **Settings**. Keyboard shortcuts use Command on macOS and Control on Linux and Windows: **R** scans, **F** finds a project, **,** opens Settings, and **[** returns to the overview. Controls expose them through `aria-keyshortcuts` and tooltips. In a project, select conversations with their checkboxes and choose **Delete**, or choose **Delete All** with nothing selected. A confirmation sheet states the count, the size freed after emptying the Trash, the provider and project, and that the files go to the Trash, kept short. It explains any blocker, such as a running Codex app server, and keeps **Delete** disabled until it is resolved. While deleting, a progress bar shows the current conversation and a count such as 68 / 273.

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

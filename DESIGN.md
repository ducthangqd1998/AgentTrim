---
version: alpha
name: AgentTrim
description: A macOS-inspired desktop workspace for inspecting local coding-agent storage.
colors:
  primary: "#2576FF"
  primary-dark: "#4F9BFF"
  on-primary: "#FFFFFF"
  on-primary-dark: "#081529"
  canvas: "#EFF2F8"
  canvas-dark: "#0E0F12"
  surface: "#FFFFFF"
  surface-dark: "#141518"
  chrome: "#F3F5FB"
  chrome-dark: "#18191C"
  on-surface: "#171C2B"
  on-surface-dark: "#F0F1F4"
  secondary-text: "#505D74"
  secondary-text-dark: "#9CA0AA"
  control-border: "#68768C"
  control-border-dark: "#6F737C"
typography:
  headline-lg: { fontFamily: "system-ui, sans-serif", fontSize: 1.75rem, fontWeight: 650, lineHeight: 1.2 }
  title-md: { fontFamily: "system-ui, sans-serif", fontSize: 1.125rem, fontWeight: 600, lineHeight: 1.35 }
  body-md: { fontFamily: "system-ui, sans-serif", fontSize: 0.875rem, fontWeight: 400, lineHeight: 1.45 }
  label-sm: { fontFamily: "system-ui, sans-serif", fontSize: 0.75rem, fontWeight: 550, lineHeight: 1.4 }
rounded: { sm: 8px, md: 10px, lg: 16px }
spacing: { xs: 4px, sm: 8px, md: 12px, lg: 16px, xl: 24px }
components:
  workspace:
    backgroundColor: "{colors.canvas}"
    textColor: "{colors.on-surface}"
  workspace-dark:
    backgroundColor: "{colors.canvas-dark}"
    textColor: "{colors.on-surface-dark}"
  panel:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.on-surface}"
    typography: "{typography.body-md}"
    rounded: "{rounded.lg}"
  panel-dark:
    backgroundColor: "{colors.surface-dark}"
    textColor: "{colors.on-surface-dark}"
    typography: "{typography.body-md}"
    rounded: "{rounded.lg}"
  sidebar:
    backgroundColor: "{colors.chrome}"
    textColor: "{colors.on-surface}"
    width: 224px
  sidebar-dark:
    backgroundColor: "{colors.chrome-dark}"
    textColor: "{colors.on-surface-dark}"
    width: 224px
  snapshot-caption:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.secondary-text}"
    typography: "{typography.label-sm}"
  snapshot-caption-dark:
    backgroundColor: "{colors.surface-dark}"
    textColor: "{colors.secondary-text-dark}"
    typography: "{typography.label-sm}"
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    rounded: "{rounded.md}"
    height: 40px
  button-primary-dark:
    backgroundColor: "{colors.primary-dark}"
    textColor: "{colors.on-primary-dark}"
    rounded: "{rounded.md}"
    height: 40px
---

## Overview

AgentTrim borrows the macOS desktop pattern of an inset sidebar, a compact toolbar, and readable content on a stable surface. Restrained frosted glass and a soft reflection along the chrome edge give the shell depth. Cool grays and a user-selectable accent color (defaulting to Blue) establish AgentTrim's identity. This document is the token source for the application. [Apple Human Interface Guidelines on materials](https://developer.apple.com/design/human-interface-guidelines/materials)

## Colors

Base tokens are light mode. The corresponding `-dark` tokens define dark mode. Light uses cool porcelain surfaces. Dark uses neutral carbon/obsidian surfaces (`#0E0F12`–`#23252A`, inspired by Antigravity Dark) with a lighter action color tuned for contrast. Use `primary` for the main action and the selection indicator. Keyboard focus shows a soft `primary` ring (`outline` in `accent-soft`); mouse clicks never draw one. Controls use a uniform 1 px border: lighter and flatter in dark mode, where a bright border reads as a hard outline. Use `control-border` for input boundaries. Use `secondary-text` for paths, metadata, and timestamps. Each status has a text label.

In Settings, **Appearance** offers **System**, **Light**, and **Dark**, plus a dropdown **Accent color** palette inspired by Antigravity (**Blue**, **Sky**, **Mint**, **Solar**, **Coral**, **Carbon**) that persists across restarts. System and Blue are the defaults. Resolve the stored preference when the shell opens so the initial frame uses the selected theme and accent.

## Typography

Use the platform system font. The page title and storage total use the headline tier. Keep table and form text in the body tier. Right-align byte values with tabular numerals. Keep captions and secondary paths readable at increased text sizes.

## Layout

Keep the native title bar and native window controls. Use a 224 px inset sidebar on wide windows and an in-flow navigation strip below 768 px. Align the toolbar to the main content. Use the 4 px spacing scale and allow wide toolbars to wrap. On narrow windows, show project and provider on the first line of a row and size and metadata on the second.

### Platform adaptations

Keep one AgentTrim identity on every OS and adapt only where the platform convention is strong. The app sets `data-platform` on the root element from the WebView user agent.

- **macOS.** Use an overlay title bar with a hidden title. The sidebar starts below the traffic lights, and the toolbar and sidebar top move the window.
- **Linux.** Keep the native title bar. Keep the root font at 16 px, so every `rem` size lands on whole pixels and WebKitGTK text stays sharp, and raise the type tokens (`--fs-xs` to `--fs-base`) by 1 px to match GNOME's body text. The app also turns off WebKitGTK's DMABUF renderer, which blurs text on some Wayland setups.
- **Windows.** Keep the native title bar and raise the root font size so body text matches the Windows default of about 14–15 px. Use tighter control radii and thin, theme-aware scrollbars.
- **Shortcuts.** Use Command on macOS and Control elsewhere: `R` scans, `F` finds a project, `,` opens Settings, and `[` returns to the overview.

## Elevation & Depth

Use frosted material inside the app window on the sidebar and toolbar. Start with a 90% mode-specific `chrome` tint, a 16 px backdrop blur, and a single subtle highlight edge. Use only app-controlled backdrops. Keep tables, forms, detail panels, and body text on opaque surfaces. Keep reflections static and avoid animated blur.

Transparency is on by default on supported WebViews. Use the opaque `chrome` token when blur is unavailable, when the user switches off **Transparency**, or when the OS requests reduced transparency or forced colors. Apply system colors for forced-color states. Offset the focus ring so it stays visible around filled controls. Keep focus and selection indicators visible in the opaque layout. Verify the resulting appearance in the WebView of each supported OS. [Tauri WebView versions](https://v2.tauri.app/reference/webview-versions/)

## Shapes

Use 16 px radii for inset chrome and content panels, 10 px for controls, and 8 px for selection fills. Keep interactive hit areas at least 44 px on coarse-pointer devices.

## Motion & Micro-interaction

Use short color transitions for hover, selection, and theme changes. Honor reduced motion with immediate state changes. Keep the scan indicator and its accessible label visible in either mode.

## Components

- **Sidebar.** Pair simple outline icons with text. Mark the current view with a tinted fill and a visible selection indicator. Place Settings below Projects in the primary navigation.
- **Toolbar.** Use a page title, the scan action, and scan status. Keep sidebar and toolbar contrast stable as content scrolls.
- **Storage summary.** Show the total and one capacity bar split by provider, in the style of the macOS Storage settings pane. Lay it flat on the content surface without cards. The legend is the provider list: a color swatch and name over the size, conversation count, and share. Selecting a provider filters the projects and dims the other segments; selecting it again clears the filter. Per-project shares stay in the table, whose share bars use the provider's color.
- **Inventory table.** Follow the native table pattern: single-line rows about 30 px tall, alternating row fills instead of rules, and column headers with thin separators. Show the project folder in its own Location column in the system font, with the home folder abbreviated to `~` and truncation at the start. Use a keyboard-visible row focus indicator and keep logical byte units visible next to values. In a project, list conversations the same way: a short ID, the storage path as Location, then Modified, Share, and Size. A disclosure row expands in place into indented label and value rows with icon-only copy buttons, never a card. Show dates as Finder does, with Today and Yesterday.
- **Destructive actions.** Confirm in an alert sheet: an icon, a question as the title, what happens and how to undo, then Cancel and a red Delete button on the right. Cancel takes initial focus. Explain blockers inside the sheet and disable Delete until they are resolved.
- **Appearance controls.** In Settings, use a labeled three-option control for System, Light, and Dark. Provide a separate Transparency toggle with state feedback. Follow system accessibility preferences whenever the OS exposes them.

## Page Archetypes

- **Projects.** Lead with logical size scanned and the time of the snapshot. Put filters directly above the inventory. Drill down in the same content area.
- **Settings.** Use a single-column layout with grouped source and appearance controls. Keep the same sidebar and toolbar materials as Projects.

## Do's and Don'ts

- Keep the frosted effect limited to navigation and toolbar surfaces.
- Keep actual text and focus contrast legible for both opaque and translucent states. Validate the translucent surfaces over the lightest and darkest backdrops the app can display.
- Use native window chrome on every platform. Reserve the AgentTrim accent and visual hierarchy for content inside the window.

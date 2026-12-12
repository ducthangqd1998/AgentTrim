// The OS the WebView runs on, and what it means for scanning and shortcuts.

import { desktop } from "./ipc";

export type Platform = "macos" | "windows" | "linux" | "other";

/** The WebView's OS: WKWebView, WebView2, and WebKitGTK all report it in the user agent. */
export const platform: Platform = (() => {
  const ua = navigator.userAgent;
  if (/Macintosh|Mac OS X/.test(ua)) return "macos";
  if (/Windows/.test(ua)) return "windows";
  if (/Linux|X11/.test(ua) && !/Android/.test(ua)) return "linux";
  return "other";
})();

export const platformNames: Record<Platform, string> = {
  macos: "macOS",
  windows: "Windows",
  linux: "Linux",
  other: "this OS",
};

/** The scanner confines reads on macOS, Windows, and Linux; other systems report unsupportedPlatform. */
export const canScan = desktop && platform !== "other";

/** The shortcut modifier for this OS: Command on macOS, Control elsewhere. */
export const modKey = platform === "macos" ? "⌘" : "Ctrl+";
export const modAria = platform === "macos" ? "Meta" : "Control";

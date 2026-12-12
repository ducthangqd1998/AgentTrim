import { desktop, platform, formatDate } from "../inventory";
import type { Group, Snapshot, Sort } from "../inventory";
import { SelectOption } from "./Dropdown";

export const sortOptions: readonly SelectOption<Sort>[] = [
  { value: "size", label: "Largest first" },
  { value: "modified", label: "Recently modified" },
];

/** When a snapshot was taken, and whether it is from an earlier session. */
export const scannedLabel = (report: Snapshot) =>
  `${report.restored ? "Last scanned" : "Scanned"} ${formatDate(report.finishedAt)}`;

export function groupKey(g: Group) {
  return `${g.provider}:${g.project ?? ""}`;
}

// With the macOS overlay title bar, the chrome itself must move the window.
export const dragRegion =
  desktop && platform === "macos" ? { "data-tauri-drag-region": true } : {};

export function percent(fraction: number) {
  return fraction > 0 && fraction < 1 ? "<1%" : `${Math.round(fraction)}%`;
}

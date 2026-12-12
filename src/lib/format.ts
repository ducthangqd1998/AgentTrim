// Display formatting for sizes, dates, and project names.

import type { Group, Sort } from "./types";
import { providerNames } from "./types";

export function formatSize(value: string | bigint) {
  const bytes = BigInt(value);
  let factor = 1n;
  let unit = "B";
  for (const next of ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"]) {
    if (bytes < factor * 1024n) break;
    factor *= 1024n;
    unit = next;
  }
  const amount =
    Number(bytes / factor) + Number(bytes % factor) / Number(factor);
  return `${new Intl.NumberFormat("en", { maximumFractionDigits: 2 }).format(amount)} ${unit}`;
}

/** A signed byte change in words that do not rely on color: "Up 3 MiB", "Down 1 KiB". */
export function formatChange(value: string | bigint) {
  const bytes = BigInt(value);
  if (bytes === 0n) return "No change";
  return `${bytes > 0n ? "Up" : "Down"} ${formatSize(bytes < 0n ? -bytes : bytes)}`;
}

const dayFormat = new Intl.DateTimeFormat("en", { dateStyle: "medium" });
const timeFormat = new Intl.DateTimeFormat("en", { timeStyle: "short" });
const relativeDay = new Intl.RelativeTimeFormat("en", { numeric: "auto" });

/** Dates as Finder shows them: "Today at 3:16 AM", "Yesterday at …", or "Nov 15, 2026 at …". */
export function formatDate(timestamp: number | null) {
  if (timestamp === null) return "Unknown";
  const date = new Date(timestamp * 1000);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const day = new Date(date);
  day.setHours(0, 0, 0, 0);
  const days = Math.round((day.getTime() - today.getTime()) / 86_400_000);
  const name =
    days === 0 || days === -1
      ? relativeDay.format(days, "day").replace(/^./, (c) => c.toUpperCase())
      : dayFormat.format(date);
  return `${name} at ${timeFormat.format(date)}`;
}

export function groupName(project: string | null) {
  return (
    project?.split(/[\\/]/).filter(Boolean).at(-1) ?? project ?? "Unassigned"
  );
}

/** Abbreviates the user's home folder to "~", as Finder and shells do. */
export function shortPath(path: string) {
  return path.replace(
    /^(\/Users\/[^/]+|\/home\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)(?=[\\/]|$)/,
    "~",
  );
}

export type Labeler = (group: Group) => string;

/**
 * Display names that stay unambiguous within one snapshot: unassigned groups name their
 * provider, and projects that share a final folder name gain their parent folder.
 */
export function groupLabels(groups: Group[]): Labeler {
  const paths = new Map<string, Set<string>>();
  for (const { project } of groups) {
    if (!project) continue;
    const name = groupName(project);
    paths.set(name, (paths.get(name) ?? new Set()).add(project));
  }
  return ({ provider, project }) => {
    if (!project) return `Unassigned (${providerNames[provider]})`;
    const name = groupName(project);
    if ((paths.get(name)?.size ?? 0) < 2) return name;
    return project.split(/[\\/]/).filter(Boolean).slice(-2).join("/");
  };
}

export function compareGroups(left: Group, right: Group, sort: Sort) {
  if (sort === "modified") {
    return (
      (right.modifiedAt ?? -Infinity) - (left.modifiedAt ?? -Infinity) ||
      groupName(left.project).localeCompare(groupName(right.project))
    );
  }
  const delta = BigInt(right.bytes) - BigInt(left.bytes);
  return delta === 0n
    ? groupName(left.project).localeCompare(groupName(right.project))
    : delta > 0n
      ? 1
      : -1;
}

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Provider = "codex" | "antigravity" | "claude";
export type Theme = "system" | "light" | "dark";
export type Accent = "blue" | "sky" | "emerald" | "amber" | "coral" | "graphite";
export type Appearance = { theme: Theme; transparency: boolean; accent: Accent };
export type Source = {
  provider: Provider;
  root: string;
  enabled: boolean;
  exclusions: string[];
};
/** A provider's cleanup rule. Both limits unset means no rule. */
export type Policy = {
  maxAgeDays: number | null;
  maxMib: number | null;
};
export const emptyPolicy: Policy = { maxAgeDays: null, maxMib: null };
/** A project's exception to its provider's rule, under every provider. */
export type ProjectRule = { kind: "keep" } | { kind: "maxAge"; days: number };
export type Schedule = "off" | "launch" | "daily";
export type AutoSummary = {
  deleted: number;
  bytes: number;
  failed: number;
  /** Conversations a rule selected but an exclusion or a missing project kept. */
  kept?: number;
  skipped: { provider: Provider; reason: string }[];
};
/** When rules run without being applied by hand. */
export type Automation = {
  schedule: Schedule;
  lowSpaceGib: number | null;
  /** Seconds since the epoch. */
  lastRun: number | null;
  lastResult: AutoSummary | null;
};
export type Settings = {
  sources: Source[];
  appearance: Appearance;
  retention: Partial<Record<Provider, Policy>>;
  /** Projects with their own cleanup rule, by project path. */
  projects: Record<string, ProjectRule>;
  automation: Automation;
  /** Scan when AgentTrim opens, and when its window returns after a while. */
  scanOnOpen: boolean;
  scopeRevision: number;
  readWarning: boolean;
};
export type SourceChange = {
  provider: Provider;
  candidateId?: number;
  enabled: boolean;
  exclusions: string[];
};
export type Coverage = {
  provider: Provider;
  recognized: boolean;
  issues: Record<string, number>;
};
export type Group = {
  provider: Provider;
  project: string | null;
  bytes: string;
  count: number;
  modifiedAt: number | null;
};
export type Entry = Omit<Group, "count"> & {
  conversationId: string;
  paths: string[];
  archived: boolean | null;
  mapping: "recorded" | "noMetadata" | "compressed" | "providerUnverified";
};
export type Snapshot = {
  scanId: number;
  scopeRevision: number;
  finishedAt: number;
  bytes: string;
  count: number;
  partial: boolean;
  /** Saved by an earlier session: shown until a scan replaces it, never cleaned from. */
  restored: boolean;
  groups: Group[];
  sources: Coverage[];
};
export type Sort = "size" | "modified";
export type Page = {
  entries: Entry[];
  nextOffset: number | null;
  total: number;
};
export type Progress =
  | { type: "observed"; scanId: number; provider: Provider; count: number }
  | {
      type: "finished";
      scanId: number;
      outcome:
        "complete" | "partial" | "cancelled" | "failed" | "settingsChanged";
      sources: Coverage[];
    };

export const desktop = isTauri();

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
export const defaults: Settings = {
  sources: [
    { provider: "codex", root: "~/.codex", enabled: true, exclusions: [] },
    {
      provider: "antigravity",
      root: "~/.gemini/antigravity",
      enabled: true,
      exclusions: [],
    },
    { provider: "claude", root: "~/.claude", enabled: true, exclusions: [] },
  ],
  appearance: { theme: "system", transparency: true, accent: "blue" },
  scopeRevision: 0,
  retention: {},
  projects: {},
  scanOnOpen: true,
  automation: { schedule: "off", lowSpaceGib: null, lastRun: null, lastResult: null },
  readWarning: false,
};

export const providerNames: Record<Provider, string> = {
  codex: "Codex",
  antigravity: "Antigravity App",
  claude: "Claude Code",
};
export const providers = Object.keys(providerNames) as Provider[];
export const getSettings = () => invoke<Settings>("get_settings");
export const getSnapshot = () => invoke<Snapshot | null>("get_snapshot");
export const pickSource = (provider: Provider) =>
  invoke<{ id: number; path: string } | null>("pick_source", { provider });
export const saveSettings = (
  source: SourceChange | null,
  appearance: Appearance | null,
  scanOnOpen: boolean | null = null,
) => invoke<Settings>("save_settings", { source, appearance, scanOnOpen });
export const cancelScan = (scanId: number) =>
  invoke<boolean>("cancel_scan", { scanId });
export const listEntries = (
  scanId: number,
  group: Group,
  sort: Sort,
  offset: number,
) =>
  invoke<Page>("list_entries", {
    query: {
      scanId,
      provider: group.provider,
      project: group.project,
      sort,
      offset,
    },
  });

/** One project group of a snapshot, optionally narrowed to some conversations. */
export type CleanupSelection = {
  scanId: number;
  provider: Provider;
  project: string | null;
  conversationIds: string[] | null;
};
/** A reviewed manual cleanup. Confirm it with its `planId`; Rust keeps the list. */
export type CleanupPlan = {
  /** Null when nothing can run, such as when every conversation is excluded. */
  planId: number | null;
  provider: Provider;
  count: number;
  bytes: string;
  /** Selected conversations kept because they hold an excluded path. */
  excluded: number;
  excludedBytes: string;
  tool: string | null;
  blocker: string | null;
};
export type CleanupFailure = { conversationId: string; reason: string };
export type CleanupReport = {
  deleted: number;
  bytes: string;
  failed: CleanupFailure[];
  /** Left alone on purpose before anything was written, such as excluded paths. */
  skipped: CleanupFailure[];
  /** Other conversations the provider removed too (Codex subagent threads), backed up. */
  alsoRemoved: string[];
  backup: { kind: "trash"; name: string } | { kind: "folder"; path: string } | null;
};
export const planCleanup = (selection: CleanupSelection) =>
  invoke<CleanupPlan>("plan_cleanup", { selection });
export const runCleanup = (planId: number) =>
  invoke<CleanupReport>("run_cleanup", { planId });

export function startScan(onMessage: (message: Progress) => void) {
  const onProgress = new Channel<Progress>();
  onProgress.onmessage = onMessage;
  return invoke<number>("start_scan", { onProgress });
}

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

const sampleTime = 1_795_182_000;
const sampleRows: [Provider, string | null, number, number][] = [
  ["codex", "/work/atlas", 640, 12],
  ["antigravity", null, 384, 9],
  ["codex", "/work/station", 192, 4],
  ["claude", "/work/atlas", 256, 7],
  ["codex", "/work/field-notes", 64, 1],
];
export const sample: Snapshot = {
  scanId: -1,
  scopeRevision: -1,
  finishedAt: sampleTime,
  bytes: "1610612736",
  count: 33,
  partial: false,
  restored: false,
  sources: [],
  groups: sampleRows.map(([provider, project, mib, count], index) => ({
    provider,
    project,
    bytes: String(mib * 1024 ** 2),
    count,
    modifiedAt: sampleTime - index * 86400,
  })),
};

export function samplePage(group: Group): Page {
  const bytes = BigInt(group.bytes);
  const count = BigInt(group.count);
  return {
    nextOffset: null,
    total: group.count,
    entries: Array.from({ length: group.count }, (_, index) => ({
      provider: group.provider,
      project: group.project,
      bytes: String(bytes / count + (index === 0 ? bytes % count : 0n)),
      modifiedAt: (group.modifiedAt ?? sampleTime) - index * 3600,
      conversationId: `demo-${String(index + 1).padStart(3, "0")}`,
      paths: [
        group.provider === "antigravity"
          ? `brain/demo-${index + 1}/`
          : group.provider === "claude"
            ? `projects/-work-atlas/demo-${index + 1}.jsonl`
            : `sessions/demo-${index + 1}.jsonl`,
      ],
      archived: group.provider === "codex" ? index % 3 === 2 : null,
      mapping: group.project ? "recorded" : "providerUnverified",
    })),
  };
}

/** Conversations a provider's rule would delete now. */
export type EntryPreview = {
  conversationId: string;
  modifiedAt: number | null;
  bytes: string;
};
export type CleanupProgress = {
  done: number;
  total: number;
  currentId: string;
};
export const listenCleanupProgress = (
  handler: (progress: CleanupProgress) => void,
) =>
  desktop
    ? listen<CleanupProgress>("cleanup:progress", (event) =>
        handler(event.payload),
      )
    : Promise.resolve(() => {});
export type RetentionPlan = {
  /** Set by a review only; the Settings preview confirms nothing. */
  planId: number | null;
  provider: Provider;
  count: number;
  bytes: string;
  projects: { project: string | null; count: number; bytes: string }[];
  entries: EntryPreview[];
  /** The safeguards keep the provider above its size limit. */
  overCap: boolean;
  /** Conversations the rule selects but an exclusion protects; not in count or bytes. */
  excluded: number;
  excludedBytes: string;
  blocker: string | null;
  /** The provider's own automatic deletion age, if it has one. */
  providerAgeDays: number | null;
};
/** Never selected by a rule: the newest of each project, and the last day's work. */
export const KEEP_NEWEST = 3;
export const saveRetention = (provider: Provider, policy: Policy) =>
  invoke<Settings>("save_retention", { provider, policy });
export const saveProjectRule = (project: string, rule: ProjectRule | null) =>
  invoke<Settings>("save_project_rule", { project, rule });
/** Totals for the Settings preview. Confirms nothing. */
export const planRetention = (
  scanId: number,
  provider: Provider,
  project?: string | null,
) =>
  invoke<RetentionPlan>("plan_retention", {
    scanId,
    provider,
    project: project ?? null,
  });
/** The list a review dialog shows, kept by Rust under `planId` until confirmed once. */
export const reviewRetention = (
  scanId: number,
  provider: Provider,
  project?: string | null,
) =>
  invoke<RetentionPlan>("review_retention", {
    scanId,
    provider,
    project: project ?? null,
  });
export const runRetention = (planId: number) =>
  invoke<CleanupReport>("run_retention", { planId });
export type AutoReport = AutoSummary & {
  at: number;
  firstFailure: string | null;
  backups: NonNullable<CleanupReport["backup"]>[];
};
export const saveAutomation = (schedule: Schedule, lowSpaceGib: number | null) =>
  invoke<Settings>("save_automation", { schedule, lowSpaceGib });
/** Runs the rules if a scheduled run is due; null when nothing ran. */
export const runAutoCleanup = () => invoke<AutoReport | null>("run_auto_cleanup");

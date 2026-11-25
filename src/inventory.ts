import { Channel, invoke, isTauri } from "@tauri-apps/api/core";

export type Provider = "codex" | "antigravity";
export type Theme = "system" | "light" | "dark";
export type Appearance = { theme: Theme; transparency: boolean };
export type Source = {
  provider: Provider;
  root: string;
  enabled: boolean;
  exclusions: string[];
};
export type Settings = {
  sources: Source[];
  appearance: Appearance;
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
export const defaults: Settings = {
  sources: [
    { provider: "codex", root: "~/.codex", enabled: true, exclusions: [] },
    {
      provider: "antigravity",
      root: "~/.gemini/antigravity",
      enabled: true,
      exclusions: [],
    },
  ],
  appearance: { theme: "system", transparency: true },
  scopeRevision: 0,
  readWarning: false,
};

export const providerNames: Record<Provider, string> = {
  codex: "Codex",
  antigravity: "Antigravity App",
};
export const getSettings = () => invoke<Settings>("get_settings");
export const getSnapshot = () => invoke<Snapshot | null>("get_snapshot");
export const pickSource = (provider: Provider) =>
  invoke<{ id: number; path: string } | null>("pick_source", { provider });
export const saveSettings = (
  source: SourceChange | null,
  appearance: Appearance | null,
) => invoke<Settings>("save_settings", { source, appearance });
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

export function formatDate(timestamp: number | null) {
  if (timestamp === null) return "Unknown";
  return new Intl.DateTimeFormat("en", {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(timestamp * 1000);
}

export function groupName(project: string | null) {
  return (
    project?.split(/[\\/]/).filter(Boolean).at(-1) ?? project ?? "Unassigned"
  );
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
  ["codex", "/work/field-notes", 64, 1],
];
export const sample: Snapshot = {
  scanId: -1,
  scopeRevision: -1,
  finishedAt: sampleTime,
  bytes: "1342177280",
  count: 26,
  partial: false,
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
          : `sessions/demo-${index + 1}.jsonl`,
      ],
      archived: group.provider === "codex" ? index % 3 === 2 : null,
      mapping: group.project ? "recorded" : "providerUnverified",
    })),
  };
}

// Synthetic inventory for the browser preview and screenshots. Never touches Tauri.

import type { Group, Page, Provider, Snapshot } from "../lib/types";

const sampleTime = 1_795_182_000;
const sampleRows: [Provider, string | null, number, number][] = [
  ["codex", "/work/atlas", 640, 12],
  ["antigravity", null, 384, 9],
  ["codex", "/work/station", 192, 4],
  ["claude", "/work/atlas", 256, 7],
  ["codex", "/work/field-notes", 64, 1],
  ["gemini", null, 48, 6],
];
export const sample: Snapshot = {
  scanId: -1,
  scopeRevision: -1,
  finishedAt: sampleTime,
  bytes: "1660944384",
  count: 39,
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

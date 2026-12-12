// Fixed storage history and cleanup log for the browser preview. Never touches Tauri.

import type { CleanupRun, Growth, Provider, StorageTrends } from "../lib/types";

const lastDay = Math.floor(1_795_182_000 / 86_400);
const mib = 1024 ** 2;
/** MiB per provider per day, oldest first; null marks a day with no scan. */
const series: Record<Provider, (number | null)[]> = {
  codex: [
    760,
    772,
    790,
    null,
    801,
    815,
    840,
    846,
    851,
    880,
    892,
    896,
    896,
    900,
    910,
    915,
    920,
    932,
    940,
    944,
    null,
    950,
    955,
    960,
    968,
    970,
    880,
    884,
    890,
    896,
  ],
  antigravity: [
    300,
    302,
    305,
    null,
    310,
    320,
    330,
    335,
    340,
    342,
    345,
    350,
    352,
    355,
    360,
    362,
    365,
    366,
    368,
    370,
    null,
    372,
    374,
    376,
    378,
    380,
    381,
    382,
    383,
    384,
  ],
  gemini: [
    30,
    30,
    31,
    null,
    32,
    33,
    33,
    34,
    35,
    36,
    36,
    37,
    38,
    39,
    40,
    40,
    41,
    42,
    42,
    43,
    null,
    44,
    45,
    45,
    46,
    46,
    47,
    47,
    48,
    48,
  ],
  claude: [
    180,
    182,
    185,
    null,
    190,
    194,
    200,
    205,
    210,
    212,
    215,
    220,
    222,
    225,
    230,
    232,
    235,
    238,
    240,
    242,
    null,
    244,
    246,
    248,
    250,
    251,
    252,
    253,
    255,
    256,
  ],
};

function label(day: number) {
  return new Date(day * 86_400_000).toISOString().slice(0, 10);
}

export function sampleTrends(
  days: 7 | 30,
  provider: Provider | null,
): StorageTrends {
  const ids = provider ? [provider] : (Object.keys(series) as Provider[]);
  const offset = 30 - days;
  const totals = Array.from({ length: days }, (_, index) => {
    const values = ids.map((id) => series[id][offset + index]);
    return values.some((value) => value === null)
      ? null
      : (values as number[]).reduce((sum, value) => sum + value, 0);
  });
  const valid = totals
    .map((value, index) => ({ value, index }))
    .filter(
      (point): point is { value: number; index: number } =>
        point.value !== null,
    );
  const first = valid[0];
  const last = valid[valid.length - 1];
  const growth = (id: Provider): Growth => {
    const values = series[id].slice(offset).filter((v) => v !== null);
    return {
      provider: id,
      key: null,
      project: null,
      unassigned: false,
      bytes: String((values[values.length - 1] - values[0]) * mib),
    };
  };
  return {
    days: totals.map((value, index) => ({
      day: label(lastDay - days + 1 + index),
      bytes: value === null ? null : String(value * mib),
      complete: value !== null,
    })),
    change:
      first && last && first.index !== last.index
        ? {
            from: label(lastDay - days + 1 + first.index),
            to: label(lastDay - days + 1 + last.index),
            bytes: String((last.value - first.value) * mib),
          }
        : null,
    providers: ids
      .map(growth)
      .sort((a, b) => Number(BigInt(b.bytes) - BigInt(a.bytes))),
    projects: [
      { provider: "codex" as const, project: "/work/atlas", bytes: 72 },
      { provider: "claude" as const, project: "/work/atlas", bytes: 30 },
      { provider: "antigravity" as const, project: null, bytes: 24 },
      { provider: "codex" as const, project: "/work/old-prototype", bytes: 8 },
    ]
      .filter((row) => !provider || row.provider === provider)
      .map((row) => ({
        provider: row.provider,
        key: row.project ?? "unassigned",
        // A project no longer in the snapshot has no path to show.
        project: row.project === "/work/old-prototype" ? null : row.project,
        unassigned: row.project === null,
        bytes: String((row.bytes * days * mib) / 30),
      })),
  };
}

export const sampleRuns: CleanupRun[] = [
  {
    id: 3,
    at: 1_795_100_000,
    trigger: "schedule",
    provider: "codex",
    deleted: 14,
    failed: 0,
    skipped: 1,
    bytes: String(92 * mib),
    backup: { kind: "trash", name: "AgentTrim backup 1795100000" },
  },
  {
    id: 2,
    at: 1_794_700_000,
    trigger: "manual",
    provider: "claude",
    deleted: 3,
    failed: 1,
    skipped: 0,
    bytes: String(18 * mib),
    backup: { kind: "folder" },
  },
  {
    id: 1,
    at: 1_794_300_000,
    trigger: "rule",
    provider: "antigravity",
    deleted: 6,
    failed: 0,
    skipped: 0,
    bytes: String(40 * mib),
    backup: null,
  },
];

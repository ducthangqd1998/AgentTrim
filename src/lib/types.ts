// Data shapes shared with the Rust backend, and the constants that describe them.

export type Provider = "codex" | "antigravity" | "claude" | "gemini";
export type Theme = "system" | "light" | "dark";
export type Accent =
  "blue" | "sky" | "emerald" | "amber" | "coral" | "graphite";
export type Appearance = {
  theme: Theme;
  transparency: boolean;
  accent: Accent;
};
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
  /** Pinned conversations, each under the source root it was pinned in. */
  pins?: Pin[];
  automation: Automation;
  /** Scan when AgentTrim opens, and when its window returns after a while. */
  scanOnOpen: boolean;
  scopeRevision: number;
  readWarning: boolean;
};
export type Pin = { provider: Provider; root: string; conversationId: string };
/** IDs pinned in a provider's current source. */
export function pinnedIds(settings: Settings, provider: Provider): Set<string> {
  const root = settings.sources.find((s) => s.provider === provider)?.root;
  return new Set(
    (settings.pins ?? [])
      .filter((pin) => pin.provider === provider && pin.root === root)
      .map((pin) => pin.conversationId),
  );
}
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
  /** Selected conversations the user pinned; deleting them needs a separate confirmation. */
  pinned: number;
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
  /** Pinned Codex threads removed along with the selection and put back. */
  restored: string[];
  backup:
    { kind: "trash"; name: string } | { kind: "folder"; path: string } | null;
};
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
export type AutoReport = AutoSummary & {
  at: number;
  firstFailure: string | null;
  backups: NonNullable<CleanupReport["backup"]>[];
};
/** One UTC day of storage history. `bytes` is null when a provider had no scan that day. */
export type DayTotal = { day: string; bytes: string | null; complete: boolean };
/** Signed byte change over a period, as a decimal string such as "-1024". */
export type Growth = {
  provider: Provider;
  key: string | null;
  /** The project path when the current snapshot still has it. */
  project: string | null;
  unassigned: boolean;
  bytes: string;
};
export type StorageTrends = {
  days: DayTotal[];
  change: { from: string; to: string; bytes: string } | null;
  providers: Growth[];
  projects: Growth[];
};
export type CleanupTrigger = "manual" | "rule" | "schedule";
/** One logged cleanup. A folder backup's path stays in Rust; reveal it by `id`. */
export type CleanupRun = {
  id: number;
  at: number;
  trigger: CleanupTrigger;
  provider: Provider;
  deleted: number;
  failed: number;
  skipped: number;
  bytes: string;
  backup: { kind: "trash"; name: string } | { kind: "folder" } | null;
};
export const RUNS_PAGE = 25;

/** Why a conversation a draft rule does not select stays. */
export type Stay =
  | "pinned"
  | "keptProject"
  | "newest"
  | "recent"
  | "noDate"
  | "excluded"
  | "withinLimits";
/** A draft rule tried on the snapshot. Nothing was saved, reviewed or deleted. */
export type Simulation = {
  before: string;
  after: string;
  selected: number;
  selectedBytes: string;
  kept: Partial<Record<Stay, number>>;
  overCap: boolean;
  keepNewest: number;
};

export type SuggestionKind =
  "old" | "archived" | "largest" | "unmatched" | "growing";
/** Why a suggested conversation is view only. */
export type Hold =
  | "excluded"
  | "keptProject"
  | "maybeKept"
  | "unclearOrigin"
  | "noDate"
  | "recent"
  | "unexpectedId"
  | "readOnly"
  | "informational";
/** The reviewable part of a suggestion in one provider and project: a manual cleanup scope. */
export type SuggestionScope = {
  provider: Provider;
  project: string | null;
  conversationIds: string[];
  bytes: string;
};
export type Suggestion = {
  kind: SuggestionKind;
  reason: string;
  reviewable: SuggestionScope[];
  count: number;
  bytes: string;
  held: Partial<Record<Hold, number>>;
  heldCount: number;
  heldBytes: string;
  projects: [Provider, string | null][];
};
export type Recommendations = {
  scanId: number;
  suggestions: Suggestion[];
  /** Reviewable conversations across suggestions, each counted once. */
  count: number;
  bytes: string;
};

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
    {
      provider: "gemini",
      root: "~/.gemini/tmp",
      enabled: false,
      exclusions: [],
    },
  ],
  appearance: { theme: "system", transparency: true, accent: "blue" },
  scopeRevision: 0,
  retention: {},
  projects: {},
  scanOnOpen: true,
  automation: {
    schedule: "off",
    lowSpaceGib: null,
    lastRun: null,
    lastResult: null,
  },
  readWarning: false,
};

export const providerNames: Record<Provider, string> = {
  codex: "Codex",
  antigravity: "Antigravity App",
  claude: "Claude Code",
  gemini: "Gemini CLI",
};
export const providers = Object.keys(providerNames) as Provider[];
/** Whether AgentTrim can delete a provider's conversations. Rust refuses the others too. */
export const canClean = (provider: Provider) => provider !== "gemini";

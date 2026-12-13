// Typed wrappers for every Tauri command and event. Nothing else calls `invoke`.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { toIpcError } from "./errors";
import { listen } from "@tauri-apps/api/event";
import type {
  Appearance,
  AutoReport,
  CleanupPlan,
  CleanupProgress,
  CleanupReport,
  CleanupRun,
  CleanupSelection,
  Group,
  Page,
  Policy,
  Progress,
  ProjectRule,
  Provider,
  Recommendations,
  RetentionPlan,
  Simulation,
  Schedule,
  Settings,
  Snapshot,
  Sort,
  SourceChange,
  StorageTrends,
} from "./types";

/** Running inside the Tauri app; false in the browser preview, which never calls Tauri. */
export const desktop = isTauri();

/** Calls a command; a failure rejects with an `IpcError`. */
function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return invoke<T>(command, args).catch((failure: unknown) => {
    throw toIpcError(failure);
  });
}

export const getSettings = () => call<Settings>("get_settings");
export const getSnapshot = () => call<Snapshot | null>("get_snapshot");
export const pickSource = (provider: Provider) =>
  call<{ id: number; path: string } | null>("pick_source", { provider });
export const saveSettings = (
  source: SourceChange | null,
  appearance: Appearance | null,
  scanOnOpen: boolean | null = null,
) => call<Settings>("save_settings", { source, appearance, scanOnOpen });
export const cancelScan = (scanId: number) =>
  call<boolean>("cancel_scan", { scanId });
export const listEntries = (
  scanId: number,
  group: Group,
  sort: Sort,
  offset: number,
) =>
  call<Page>("list_entries", {
    query: {
      scanId,
      provider: group.provider,
      project: group.project,
      sort,
      offset,
    },
  });

export const planCleanup = (selection: CleanupSelection) =>
  call<CleanupPlan>("plan_cleanup", { selection });
/** Confirms a reviewed plan. `confirmPinned` is the separate consent for pinned items. */
export const runCleanup = (planId: number, confirmPinned = false) =>
  call<CleanupReport>("run_cleanup", { planId, confirmPinned });
export const savePin = (
  scanId: number,
  provider: Provider,
  conversationId: string,
  pinned: boolean,
) => call<Settings>("save_pin", { scanId, provider, conversationId, pinned });

export function startScan(onMessage: (message: Progress) => void) {
  const onProgress = new Channel<Progress>();
  onProgress.onmessage = onMessage;
  return call<number>("start_scan", { onProgress });
}

export const listenCleanupProgress = (
  handler: (progress: CleanupProgress) => void,
) =>
  desktop
    ? listen<CleanupProgress>("cleanup:progress", (event) =>
        handler(event.payload),
      )
    : Promise.resolve(() => {});
export const saveRetention = (provider: Provider, policy: Policy) =>
  call<Settings>("save_retention", { provider, policy });
export const saveProjectRule = (project: string, rule: ProjectRule | null) =>
  call<Settings>("save_project_rule", { project, rule });
/** Totals for the Settings preview. Confirms nothing. */
export const planRetention = (
  scanId: number,
  provider: Provider,
  project?: string | null,
) =>
  call<RetentionPlan>("plan_retention", {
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
  call<RetentionPlan>("review_retention", {
    scanId,
    provider,
    project: project ?? null,
  });
export const runRetention = (planId: number) =>
  call<CleanupReport>("run_retention", { planId });
/** Tries a draft rule on a snapshot; saves nothing and issues no plan. */
export const simulateRetention = (
  scanId: number,
  provider: Provider,
  policy: Policy,
  keepNewest: number,
) =>
  call<Simulation>("simulate_retention", {
    scanId,
    provider,
    policy,
    keepNewest,
  });
export const saveAutomation = (
  schedule: Schedule,
  lowSpaceGib: number | null,
) => call<Settings>("save_automation", { schedule, lowSpaceGib });
/** Runs the rules if a scheduled run is due; null when nothing ran. */
export const runAutoCleanup = () => call<AutoReport | null>("run_auto_cleanup");

/** Daily totals for the last 7 or 30 UTC days within the current sources. */
export const getStorageHistory = (days: 7 | 30, provider: Provider | null) =>
  call<StorageTrends>("get_storage_history", { days, provider });
/** Deletes AgentTrim's own trend history; sources, rules and snapshots stay. */
export const clearStorageHistory = () => call<void>("clear_storage_history");
/** A page of logged cleanups, newest first; pass the last `id` for the next page. */
export const listCleanupRuns = (before: number | null) =>
  call<CleanupRun[]>("list_cleanup_runs", { before });
/** Opens a logged run's backup folder after Rust checks it is still one. */
export const revealCleanupBackup = (runId: number) =>
  call<void>("reveal_cleanup_backup", { runId });
/** What to review for cleanup in a snapshot, with reasons. Deletes nothing. */
export const getRecommendations = (scanId: number) =>
  call<Recommendations>("get_recommendations", { scanId });

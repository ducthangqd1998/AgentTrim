// Typed wrappers for every Tauri command and event. Nothing else calls `invoke`.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Appearance,
  AutoReport,
  CleanupPlan,
  CleanupProgress,
  CleanupReport,
  CleanupSelection,
  Group,
  Page,
  Policy,
  Progress,
  ProjectRule,
  Provider,
  RetentionPlan,
  Schedule,
  Settings,
  Snapshot,
  Sort,
  SourceChange,
} from "./types";

/** Running inside the Tauri app; false in the browser preview, which never calls Tauri. */
export const desktop = isTauri();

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

export const planCleanup = (selection: CleanupSelection) =>
  invoke<CleanupPlan>("plan_cleanup", { selection });
export const runCleanup = (planId: number) =>
  invoke<CleanupReport>("run_cleanup", { planId });

export function startScan(onMessage: (message: Progress) => void) {
  const onProgress = new Channel<Progress>();
  onProgress.onmessage = onMessage;
  return invoke<number>("start_scan", { onProgress });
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
export const saveAutomation = (schedule: Schedule, lowSpaceGib: number | null) =>
  invoke<Settings>("save_automation", { schedule, lowSpaceGib });
/** Runs the rules if a scheduled run is due; null when nothing ran. */
export const runAutoCleanup = () => invoke<AutoReport | null>("run_auto_cleanup");

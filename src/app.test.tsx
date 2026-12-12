import { fireEvent, render, screen, waitFor } from "@testing-library/preact";
import { expect, it } from "vitest";
import { App } from "./app";
import { defaults, type Settings, type Snapshot } from "./inventory";
import { tauri } from "./test/tauri";

const settings: Settings = { ...defaults, scanOnOpen: true };

const snapshot = (overrides: Partial<Snapshot> = {}): Snapshot => ({
  scanId: 1,
  scopeRevision: 0,
  finishedAt: Math.floor(Date.now() / 1000),
  bytes: "1024",
  count: 1,
  partial: false,
  restored: false,
  groups: [{ provider: "codex", project: "/work/atlas", bytes: "1024", count: 1, modifiedAt: null }],
  sources: [{ provider: "codex", recognized: true, issues: {} }],
  ...overrides,
});

function desktopApp(saved: Snapshot | null) {
  tauri.on("get_settings", settings);
  tauri.on("get_snapshot", saved);
  tauri.hold("start_scan");
  tauri.on("run_auto_cleanup", null);
  return render(<App />);
}

it("changing the theme saves it without starting another scan", async () => {
  desktopApp(null);
  await waitFor(() => expect(tauri.callsTo("start_scan").length).toBe(1));
  tauri.on("save_settings", (args: Record<string, unknown>) => ({
    ...settings,
    appearance: args.appearance,
  }));
  fireEvent.keyDown(document, { key: ",", metaKey: true, ctrlKey: true });
  fireEvent.click(await screen.findByRole("button", { name: "Dark" }));
  await waitFor(() => expect(document.documentElement.dataset.theme).toBe("dark"));
  expect(tauri.callsTo("start_scan").length).toBe(1);
});

it("shows a restored snapshot as an earlier session's results", async () => {
  desktopApp(snapshot({ restored: true }));
  expect((await screen.findAllByText(/Last scanned/)).length).toBeGreaterThan(0);
});

it("flags a partial snapshot", async () => {
  desktopApp(
    snapshot({
      partial: true,
      sources: [{ provider: "codex", recognized: true, issues: { entryLimit: 1 } }],
    }),
  );
  await screen.findByText("Some storage could not be scanned.");
});

it("starts in the empty state with no snapshot", async () => {
  tauri.on("get_settings", { ...settings, scanOnOpen: false });
  tauri.on("get_snapshot", null);
  tauri.on("run_auto_cleanup", null);
  render(<App />);
  await waitFor(() => expect(tauri.callsTo("get_snapshot").length).toBe(1));
  expect(tauri.callsTo("start_scan")).toEqual([]);
  await screen.findAllByRole("button", { name: /Scan/ });
});

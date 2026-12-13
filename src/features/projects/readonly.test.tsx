import { render, screen } from "@testing-library/preact";
import { expect, it } from "vitest";
import { App } from "../../app";
import {
  canClean,
  defaults,
  emptyPolicy,
  providerNames,
  providers,
  type Group,
  type Page,
  type Provider,
  type Snapshot,
} from "../../inventory";
import { tauri } from "../../test/tauri";
import { ProjectDetail } from "./ProjectDetail";

const group = (provider: Provider): Group => ({
  provider,
  project: null,
  bytes: "100",
  count: 1,
  modifiedAt: 1,
});
const report = (provider: Provider): Snapshot => ({
  scanId: 2,
  scopeRevision: 0,
  finishedAt: 1_800_000_000,
  bytes: "100",
  count: 1,
  partial: false,
  restored: false,
  groups: [group(provider)],
  sources: [{ provider, recognized: true, issues: {} }],
});
const page = (provider: Provider): Page => ({
  entries: [
    {
      provider,
      project: null,
      bytes: "100",
      modifiedAt: 1_800_000_000,
      conversationId:
        provider === "gemini"
          ? "session-2026-12-01T08-00-e086460b"
          : "00000000-0000-4000-8000-000000000001",
      paths: ["a"],
      archived: null,
      mapping: "providerUnverified",
    },
  ],
  nextOffset: null,
  total: 1,
});

function detail(provider: Provider) {
  tauri.on("list_entries", page(provider));
  render(
    <ProjectDetail
      group={group(provider)}
      label="Unassigned"
      report={report(provider)}
      demo={false}
      heading={{ current: null }}
      busy={null}
      onCleaned={() => {}}
      rule={null}
      inheritedPolicy={emptyPolicy}
      pinned={new Set()}
      onPin={async () => {}}
    />,
  );
}

it("Gemini CLI is read-only: no delete, no pins, and it says so", async () => {
  detail("gemini");
  await screen.findByText(/Gemini CLI is read-only/);
  expect(screen.queryByRole("button", { name: /Delete/ })).toBeNull();
  expect(
    screen.queryByRole("button", { name: /^Pin conversation/ }),
  ).toBeNull();
  expect(screen.queryByLabelText(/Select conversation/)).toBeNull();
});

it.each(["codex", "antigravity", "claude"] as const)(
  "%s keeps its cleanup actions",
  async (provider) => {
    detail(provider);
    await screen.findByLabelText(/Select conversation/);
    expect(screen.getByRole("button", { name: "Delete All…" })).toBeTruthy();
    expect(screen.queryByText(/is read-only/)).toBeNull();
  },
);

it("knows the four providers and which ones it can clean", () => {
  expect(providers).toEqual(["codex", "antigravity", "claude", "gemini"]);
  expect(providerNames.gemini).toBe("Gemini CLI");
  expect(providers.filter(canClean)).toEqual([
    "codex",
    "antigravity",
    "claude",
  ]);
  // The new source starts off.
  expect(
    defaults.sources.find((source) => source.provider === "gemini")?.enabled,
  ).toBe(false);
});

it("shows a Gemini CLI scan in the overview and marks the source read-only in Settings", async () => {
  const settings = {
    ...defaults,
    scanOnOpen: false,
    sources: defaults.sources.map((source) => ({
      ...source,
      enabled: source.provider === "gemini",
    })),
  };
  tauri.on("get_settings", settings);
  tauri.on("get_snapshot", report("gemini"));
  tauri.on("run_auto_cleanup", null);
  tauri.on("get_recommendations", {
    scanId: 2,
    suggestions: [],
    count: 0,
    bytes: "0",
  });
  render(<App />);
  expect((await screen.findAllByText("Gemini CLI")).length).toBeGreaterThan(0);
  screen.getByRole("button", { name: /^Settings/ }).click();
  expect(
    await screen.findByText(/Read-only: AgentTrim measures it/),
  ).toBeTruthy();
  // No cleanup rule row and no simulator for a read-only provider.
  expect(screen.queryByText("Try a rule")).toBeNull();
});

import { fireEvent, render, screen, waitFor } from "@testing-library/preact";
import { expect, it, vi } from "vitest";
import {
  IpcError,
  RUNS_PAGE,
  formatChange,
  sampleTrends,
  type CleanupRun,
  type StorageTrends as Trends,
} from "../../inventory";
import { tauri } from "../../test/tauri";
import { CleanupHistory } from "./CleanupHistory";
import { StorageTrends } from "./StorageTrends";

const trends = (patch: Partial<Trends> = {}): Trends => ({
  days: [
    { day: "2026-12-10", bytes: "1048576", complete: true },
    { day: "2026-12-11", bytes: null, complete: false },
    { day: "2026-12-12", bytes: "524288", complete: true },
  ],
  change: { from: "2026-12-10", to: "2026-12-12", bytes: "-524288" },
  providers: [],
  projects: [
    {
      provider: "codex",
      key: "a",
      project: "/work/atlas",
      unassigned: false,
      bytes: "2048",
    },
    {
      provider: "codex",
      key: "b",
      project: null,
      unassigned: false,
      bytes: "1024",
    },
  ],
  ...patch,
});

function renderTrends(load: (days: 7 | 30) => Promise<Trends>, open = vi.fn()) {
  render(
    <StorageTrends
      demo={false}
      load={load}
      inSnapshot={(_, project) => project === "/work/atlas"}
      onOpenProject={open}
    />,
  );
  return open;
}

it("says how storage changed in words and leaves missing days out", async () => {
  renderTrends(async () => trends());
  expect(await screen.findByText("Down 512 KiB")).toBeTruthy();
  expect(screen.getByText(/1 day has no scan/)).toBeTruthy();
  // The table spells out each day, including the missing one.
  expect(screen.getByText("No scan")).toBeTruthy();
});

it("links projects still in the snapshot and names ones that are gone", async () => {
  const open = renderTrends(async () => trends());
  fireEvent.click(await screen.findByRole("button", { name: "atlas" }));
  expect(open).toHaveBeenCalledWith("codex", "/work/atlas");
  expect(screen.getByText("A project no longer in the scan")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /no longer/ })).toBeNull();
});

it("shows a first-run note and a database error without breaking", async () => {
  renderTrends(async () =>
    trends({
      days: [{ day: "2026-12-12", bytes: null, complete: false }],
      change: null,
      projects: [],
    }),
  );
  expect(await screen.findByText(/No history yet/)).toBeTruthy();
  document.body.innerHTML = "";
  renderTrends(async () => {
    throw new IpcError("unknown", "Storage history is unavailable.", false);
  });
  expect(
    await screen.findByText(
      /Storage history is unavailable\. Scans and cleanups still work\./,
    ),
  ).toBeTruthy();
});

it("ignores a slow answer for a period the user already left", async () => {
  let finishSeven: (value: Trends) => void = () => {};
  renderTrends((days) =>
    days === 7
      ? new Promise((resolve) => (finishSeven = resolve))
      : Promise.resolve(
          trends({
            change: { from: "2026-12-01", to: "2026-12-12", bytes: "1024" },
            projects: [],
          }),
        ),
  );
  fireEvent.click(screen.getByRole("button", { name: "30 days" }));
  expect(await screen.findByText("Up 1 KiB")).toBeTruthy();
  finishSeven(trends());
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(screen.queryByText("Down 512 KiB")).toBeNull();
});

it("uses fixed sample data in the preview", () => {
  expect(sampleTrends(7, null)).toEqual(sampleTrends(7, null));
  expect(sampleTrends(30, "codex").days).toHaveLength(30);
  expect(sampleTrends(30, null).days.some((day) => day.bytes === null)).toBe(
    true,
  );
  expect(formatChange("0")).toBe("No change");
});

const run = (id: number, backup: CleanupRun["backup"]): CleanupRun => ({
  id,
  at: 1_800_000_000,
  trigger: "manual",
  provider: "claude",
  deleted: 2,
  failed: 1,
  skipped: 0,
  bytes: "2048",
  backup,
});

it("shows where each backup went and reveals folders by run ID only", async () => {
  const reveal = vi.fn(async () => {
    throw new IpcError(
      "unknown",
      "That backup folder is no longer there.",
      false,
    );
  });
  render(
    <CleanupHistory
      demo={false}
      list={async () => [
        run(3, { kind: "trash", name: "AgentTrim backup 3" }),
        run(2, { kind: "folder" }),
        run(1, null),
      ]}
      reveal={reveal}
    />,
  );
  expect(
    await screen.findByText(/In the Trash as “AgentTrim backup 3”/),
  ).toBeTruthy();
  expect(screen.getByText("No backup recorded.")).toBeTruthy();
  expect(screen.getAllByText(/2 KiB moved to backup/)).toHaveLength(3);
  fireEvent.click(screen.getByRole("button", { name: /Show backup/ }));
  expect(await screen.findByRole("alert")).toHaveProperty(
    "textContent",
    "That backup folder is no longer there.",
  );
  expect(reveal).toHaveBeenCalledWith(2);
});

it("pages older runs from the last ID shown", async () => {
  const list = vi.fn(async (before: number | null) =>
    before === null
      ? Array.from({ length: RUNS_PAGE }, (_, index) => run(100 - index, null))
      : [run(1, null)],
  );
  render(<CleanupHistory demo={false} list={list} />);
  fireEvent.click(await screen.findByRole("button", { name: "Show older" }));
  await waitFor(() =>
    expect(screen.getAllByText("No backup recorded.")).toHaveLength(
      RUNS_PAGE + 1,
    ),
  );
  expect(list).toHaveBeenLastCalledWith(100 - RUNS_PAGE + 1);
  expect(screen.queryByRole("button", { name: "Show older" })).toBeNull();
});

it("calls the history commands with typed arguments", async () => {
  tauri.on("list_cleanup_runs", () => []);
  render(<CleanupHistory demo={false} />);
  expect(await screen.findByText("No cleanups yet.")).toBeTruthy();
  expect(tauri.callsTo("list_cleanup_runs")[0].args).toEqual({ before: null });
});

import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/preact";
import { expect, it } from "vitest";
import { App } from "../../app";
import {
  defaults,
  emptyPolicy,
  type Entry,
  type Group,
  type Page,
  type Snapshot,
} from "../../inventory";
import { tauri } from "../../test/tauri";
import { ProjectDetail } from "./ProjectDetail";

const group: Group = {
  provider: "claude",
  project: "/work/atlas",
  bytes: "3000",
  count: 150,
  modifiedAt: 1,
};

const report: Snapshot = {
  scanId: 4,
  scopeRevision: 0,
  finishedAt: Math.floor(Date.now() / 1000),
  bytes: "6000",
  count: 151,
  partial: false,
  restored: false,
  groups: [
    group,
    {
      provider: "codex",
      project: "/work/station",
      bytes: "3000",
      count: 1,
      modifiedAt: 1,
    },
  ],
  sources: [],
};

const entry = (index: number): Entry => ({
  provider: "claude",
  project: "/work/atlas",
  bytes: "20",
  modifiedAt: 1_800_000_000,
  conversationId: `00000000-0000-0000-0000-${String(index).padStart(12, "0")}`,
  paths: [`projects/-work-atlas/${index}.jsonl`],
  archived: null,
  mapping: "recorded",
});

const page = (offset: number): Page => ({
  entries: Array.from({ length: offset === 0 ? 100 : 50 }, (_, index) =>
    entry(offset + index),
  ),
  nextOffset: offset === 0 ? 100 : null,
  total: 150,
});

function detail() {
  tauri.on("list_entries", (args: Record<string, unknown>) =>
    page((args.query as { offset: number }).offset),
  );
  return render(
    <ProjectDetail
      group={group}
      label="atlas"
      report={report}
      demo={false}
      heading={{ current: null }}
      busy={null}
      onCleaned={() => {}}
      rule={null}
      inheritedPolicy={emptyPolicy}
    />,
  );
}

it("pages through a project's conversations", async () => {
  detail();
  await screen.findByLabelText(
    `Select conversation ${entry(0).conversationId}`,
  );
  fireEvent.click(screen.getByRole("button", { name: "Next" }));
  await screen.findByLabelText(
    `Select conversation ${entry(149).conversationId}`,
  );
  expect(
    tauri
      .callsTo("list_entries")
      .map((call) => (call.args.query as { offset: number }).offset),
  ).toEqual([0, 100]);
  expect(screen.getByRole("button", { name: "Next" })).toHaveProperty(
    "disabled",
    true,
  );
});

it("deletes only the selected conversations, and the dialog closes from the keyboard", async () => {
  detail();
  tauri.hold("plan_cleanup");
  fireEvent.click(
    await screen.findByLabelText(
      `Select conversation ${entry(1).conversationId}`,
    ),
  );
  fireEvent.click(
    screen.getByLabelText(`Select conversation ${entry(2).conversationId}`),
  );
  fireEvent.click(screen.getByRole("button", { name: "Delete 2…" }));
  await waitFor(() => expect(tauri.callsTo("plan_cleanup").length).toBe(1));
  expect(tauri.callsTo("plan_cleanup")[0].args).toEqual({
    selection: {
      scanId: 4,
      provider: "claude",
      project: "/work/atlas",
      conversationIds: [entry(1).conversationId, entry(2).conversationId],
    },
  });
  const dialog = document.querySelector("dialog")!;
  // Cancel takes focus when the modal opens, so Enter never deletes by accident.
  expect(within(dialog).getByRole("button", { name: "Cancel" })).toHaveProperty(
    "autofocus",
    true,
  );
  // Escape fires `cancel` on a modal dialog.
  fireEvent(dialog, new Event("cancel", { cancelable: true }));
  await waitFor(() => expect(document.querySelector("dialog")).toBeNull());
  // The selection is kept for another try.
  expect(screen.getByRole("button", { name: "Delete 2…" })).toBeTruthy();
});

it("filters projects by name in the project list", async () => {
  tauri.on("get_settings", { ...defaults, scanOnOpen: false });
  tauri.on("get_snapshot", report);
  tauri.on("run_auto_cleanup", null);
  render(<App />);
  // The sidebar always lists every project; the table follows the search.
  const before = (await screen.findAllByText("station")).length;
  fireEvent.input(screen.getByLabelText("Find projects"), {
    target: { value: "atl" },
  });
  await waitFor(() =>
    expect(screen.queryAllByText("station").length).toBe(before - 1),
  );
  await screen.findByText(/Showing 1 of 2 projects/);
  expect(screen.getAllByText("atlas").length).toBeGreaterThan(0);
});

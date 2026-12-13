import { fireEvent, render, screen, waitFor } from "@testing-library/preact";
import { expect, it, vi } from "vitest";
import {
  defaults,
  emptyPolicy,
  pinnedIds,
  type CleanupPlan,
  type Entry,
  type Group,
  type Page,
  type Snapshot,
} from "../../inventory";
import { tauri } from "../../test/tauri";
import { CleanupDialog } from "../cleanup/CleanupDialog";
import { ProjectDetail } from "./ProjectDetail";

const group: Group = {
  provider: "codex",
  project: "/work/atlas",
  bytes: "3000",
  count: 150,
  modifiedAt: 1,
};
const report: Snapshot = {
  scanId: 4,
  scopeRevision: 0,
  finishedAt: 1_800_000_000,
  bytes: "3000",
  count: 150,
  partial: false,
  restored: false,
  groups: [group],
  sources: [],
};
const id = (index: number) =>
  `00000000-0000-4000-8000-${String(index).padStart(12, "0")}`;
const entry = (index: number): Entry => ({
  provider: "codex",
  project: "/work/atlas",
  bytes: "20",
  modifiedAt: 1_800_000_000,
  conversationId: id(index),
  paths: [`sessions/${index}.jsonl`],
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

function detail(pinned: Set<string>, onPin = vi.fn(async () => {})) {
  tauri.on("list_entries", (args: Record<string, unknown>) =>
    page((args.query as { offset: number }).offset),
  );
  render(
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
      pinned={pinned}
      onPin={onPin}
    />,
  );
  return onPin;
}

const pinButton = (index: number) =>
  screen.findByRole("button", { name: `Pin conversation ${id(index)}` });

it("pins from a labelled button and shows saving, then the saved state", async () => {
  let finish: () => void = () => {};
  const onPin = detail(
    new Set(),
    vi.fn(() => new Promise<void>((resolve) => (finish = resolve))),
  );
  const button = await pinButton(3);
  fireEvent.click(button);
  expect(onPin).toHaveBeenCalledWith(id(3), true);
  expect(button.textContent).toContain("Saving…");
  expect(button).toHaveProperty("disabled", true);
  finish();
  await waitFor(() => expect(button).toHaveProperty("disabled", false));
});

it("keeps the pin as saved when saving fails", async () => {
  detail(
    new Set([id(5)]),
    vi.fn(async () => {
      throw "Could not save local settings.";
    }),
  );
  const unpin = await screen.findByRole("button", {
    name: `Unpin conversation ${id(5)}`,
  });
  expect(unpin.getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(unpin);
  expect(await screen.findByRole("alert")).toHaveProperty(
    "textContent",
    "Could not save local settings.",
  );
  expect(
    screen.getByRole("button", { name: `Unpin conversation ${id(5)}` }),
  ).toBeTruthy();
});

it("filters to pinned conversations", async () => {
  detail(new Set([id(7)]));
  await pinButton(1);
  fireEvent.click(screen.getByLabelText("Pinned only"));
  expect(
    screen.queryByRole("button", { name: `Pin conversation ${id(1)}` }),
  ).toBeNull();
  expect(
    screen.getByRole("button", { name: `Unpin conversation ${id(7)}` }),
  ).toBeTruthy();
  expect(screen.getAllByText("Pinned").length).toBeGreaterThan(0);
});

it("a selection across pages that includes pins needs its own confirmation", async () => {
  detail(new Set([id(1)]));
  tauri.on("plan_cleanup", { ...plan(), count: 2, pinned: 1 });
  fireEvent.click(await screen.findByLabelText(`Select conversation ${id(1)}`));
  fireEvent.click(screen.getByRole("button", { name: "Next" }));
  fireEvent.click(
    await screen.findByLabelText(`Select conversation ${id(120)}`),
  );
  fireEvent.click(screen.getByRole("button", { name: "Delete 2…" }));
  await waitFor(() => expect(tauri.callsTo("plan_cleanup")).toHaveLength(1));
  expect(
    (
      tauri.callsTo("plan_cleanup")[0].args.selection as {
        conversationIds: string[];
      }
    ).conversationIds,
  ).toEqual([id(1), id(120)]);
  expect(
    await screen.findByLabelText("Also delete 1 pinned conversation"),
  ).toBeTruthy();
});

const plan = (): CleanupPlan => ({
  planId: 12,
  provider: "codex",
  count: 3,
  bytes: "60",
  excluded: 0,
  excludedBytes: "0",
  pinned: 2,
  tool: "codex",
  blocker: null,
});

it("Delete stays off until pinned conversations are confirmed, and Rust gets the consent", async () => {
  tauri.on("plan_cleanup", plan());
  tauri.on("run_cleanup", {
    deleted: 3,
    bytes: "60",
    failed: [],
    skipped: [],
    alsoRemoved: [],
    restored: [],
    backup: null,
  });
  const done = vi.fn();
  render(
    <CleanupDialog
      selection={{
        scanId: 4,
        provider: "codex",
        project: "/work/atlas",
        conversationIds: null,
      }}
      label="atlas"
      onClose={() => {}}
      onDone={done}
    />,
  );
  const consent = await screen.findByLabelText(
    "Also delete 2 pinned conversations",
  );
  const remove = screen.getByRole("button", { name: "Delete" });
  expect(remove).toHaveProperty("disabled", true);
  fireEvent.click(consent);
  expect(remove).toHaveProperty("disabled", false);
  // Unchecking takes the consent back.
  fireEvent.click(consent);
  expect(remove).toHaveProperty("disabled", true);
  fireEvent.click(consent);
  fireEvent.click(remove);
  await waitFor(() => expect(done).toHaveBeenCalled());
  expect(tauri.callsTo("run_cleanup")[0].args).toEqual({
    planId: 12,
    confirmPinned: true,
  });
});

it("cancelling the pinned confirmation runs nothing", async () => {
  tauri.on("plan_cleanup", plan());
  const close = vi.fn();
  render(
    <CleanupDialog
      selection={{
        scanId: 4,
        provider: "codex",
        project: "/work/atlas",
        conversationIds: null,
      }}
      label="atlas"
      onClose={close}
      onDone={() => {}}
    />,
  );
  fireEvent.click(
    await screen.findByLabelText("Also delete 2 pinned conversations"),
  );
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(close).toHaveBeenCalled();
  expect(tauri.callsTo("run_cleanup")).toHaveLength(0);
});

it("reads pins of the current source root only", () => {
  const settings = {
    ...defaults,
    pins: [
      { provider: "codex" as const, root: "~/.codex", conversationId: "a" },
      { provider: "codex" as const, root: "/elsewhere", conversationId: "b" },
      { provider: "claude" as const, root: "~/.codex", conversationId: "c" },
    ],
  };
  expect([...pinnedIds(settings, "codex")]).toEqual(["a"]);
});

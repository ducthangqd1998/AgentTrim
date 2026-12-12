import { fireEvent, render, screen, waitFor } from "@testing-library/preact";
import { expect, it, vi } from "vitest";
import type { CleanupPlan, Recommendations } from "../../inventory";
import { tauri } from "../../test/tauri";
import { Suggestions } from "./Suggestions";

const ids = [
  "00000000-0000-4000-8000-000000000001",
  "00000000-0000-4000-8000-000000000002",
];

const result = (patch: Partial<Recommendations> = {}): Recommendations => ({
  scanId: 7,
  count: 2,
  bytes: "3072",
  suggestions: [
    {
      kind: "old",
      reason: "Not changed in more than 90 days.",
      reviewable: [
        {
          provider: "codex",
          project: "/work/atlas",
          conversationIds: ids,
          bytes: "3072",
        },
      ],
      count: 2,
      bytes: "3072",
      held: { keptProject: 1, excluded: 2 },
      heldCount: 3,
      heldBytes: "1024",
      projects: [],
    },
    {
      kind: "growing",
      reason: "Grew the most in the last 30 days.",
      reviewable: [],
      count: 0,
      bytes: "0",
      held: { informational: 4 },
      heldCount: 4,
      heldBytes: "4096",
      projects: [["claude", "/work/station"]],
    },
  ],
  ...patch,
});

const plan = (patch: Partial<CleanupPlan> = {}): CleanupPlan => ({
  planId: 9,
  provider: "codex",
  count: 2,
  bytes: "3072",
  excluded: 0,
  excludedBytes: "0",
  pinned: 0,
  tool: "codex",
  blocker: null,
  ...patch,
});

function show(recommendations = result(), busy: string | null = null) {
  const open = vi.fn();
  const cleaned = vi.fn();
  render(
    <Suggestions
      scanId={7}
      busy={busy}
      load={async () => recommendations}
      onOpenProject={open}
      onCleaned={cleaned}
    />,
  );
  return { open, cleaned };
}

const reviewButton = () =>
  screen.findByRole("button", { name: "Review 2 from Codex · atlas" });

it("explains each suggestion and what stays view only", async () => {
  show();
  expect(
    await screen.findByText("Not changed in more than 90 days."),
  ).toBeTruthy();
  expect(screen.getByText(/2 to review/)).toBeTruthy();
  expect(
    screen.getByText(/1 are in a project you keep, 2 hold an excluded path/),
  ).toBeTruthy();
});

it("opening a review asks for a new plan with just the suggested conversations and deletes nothing", async () => {
  tauri.on("plan_cleanup", plan());
  show();
  fireEvent.click(await reviewButton());
  await waitFor(() => expect(tauri.callsTo("plan_cleanup")).toHaveLength(1));
  expect(tauri.callsTo("plan_cleanup")[0].args).toEqual({
    selection: {
      scanId: 7,
      provider: "codex",
      project: "/work/atlas",
      conversationIds: ids,
    },
  });
  // Cancel closes the review without running anything.
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(tauri.callsTo("run_cleanup")).toHaveLength(0);
});

it("confirms only the reviewed plan and reports back", async () => {
  tauri.on("plan_cleanup", plan());
  tauri.on("run_cleanup", {
    deleted: 2,
    bytes: "3072",
    failed: [],
    skipped: [],
    alsoRemoved: [],
    restored: [],
    backup: null,
  });
  const { cleaned } = show();
  fireEvent.click(await reviewButton());
  const remove = await screen.findByRole("button", { name: "Delete" });
  await waitFor(() => expect(remove).toHaveProperty("disabled", false));
  fireEvent.click(remove);
  await waitFor(() => expect(cleaned).toHaveBeenCalled());
  expect(tauri.callsTo("run_cleanup")[0].args).toEqual({
    planId: 9,
    confirmPinned: false,
  });
});

it("keeps Delete off when the suggestion no longer qualifies or the snapshot changed", async () => {
  tauri.on(
    "plan_cleanup",
    plan({ planId: null, count: 0, excluded: 2, blocker: "Nothing left." }),
  );
  show();
  fireEvent.click(await reviewButton());
  await screen.findByText(/Nothing left\.|excluded/);
  expect(screen.getByRole("button", { name: "Delete" })).toHaveProperty(
    "disabled",
    true,
  );
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

  tauri.on("plan_cleanup", () =>
    Promise.reject({
      code: "sourceChanged",
      message: "This scan was replaced. Scan again.",
      retryable: false,
    }),
  );
  fireEvent.click(await reviewButton());
  expect(await screen.findByRole("alert")).toHaveProperty(
    "textContent",
    "This scan was replaced. Scan again.",
  );
  expect(screen.getByRole("button", { name: "Delete" })).toHaveProperty(
    "disabled",
    true,
  );
});

it("handles an empty list, a busy scan and growth links", async () => {
  const { open } = show(result({ suggestions: [], count: 0, bytes: "0" }));
  expect(
    await screen.findByText("Nothing stands out in this scan."),
  ).toBeTruthy();
  document.body.innerHTML = "";
  const busy = show(result(), "Wait for the scan to finish");
  expect(await reviewButton()).toHaveProperty("disabled", true);
  fireEvent.click(
    screen.getByRole("button", { name: "Claude Code · station" }),
  );
  expect(busy.open).toHaveBeenCalledWith("claude", "/work/station");
  expect(open).not.toHaveBeenCalled();
});

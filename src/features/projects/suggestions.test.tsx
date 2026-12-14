import { fireEvent, render, screen, waitFor } from "@testing-library/preact";
import { expect, it, vi } from "vitest";
import type { CleanupPlan, Entry, Recommendations } from "../../inventory";
import { tauri } from "../../test/tauri";
import { Suggestions } from "./Suggestions";
import { SuggestionDetail } from "./SuggestionDetail";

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

function show(
  recommendations = result(),
  busy: string | null = null,
  totalBytes = "6144",
) {
  const open = vi.fn();
  const cleaned = vi.fn();
  render(
    <Suggestions
      scanId={7}
      totalBytes={totalBytes}
      busy={busy}
      load={async () => recommendations}
      onOpenProject={open}
      onCleaned={cleaned}
    />,
  );
  return { open, cleaned };
}

async function expandBanner() {
  const cta = await screen.findByRole("button", {
    name: /Review 2 conversations/,
  });
  if (cta.getAttribute("aria-expanded") === "false") {
    fireEvent.click(cta);
  }
  return cta;
}

const reviewButton = async () => {
  await expandBanner();
  return screen.findByRole("button", { name: "Review 2 from Codex · atlas" });
};

it("explains each suggestion and what stays view only", async () => {
  show();
  expect(
    await screen.findByText(/2 conversations to review use 3 KiB/),
  ).toBeTruthy();
  expect(screen.getByText(/about 50% of all storage/)).toBeTruthy();
  await expandBanner();
  expect(
    await screen.findByText("Not changed in more than 90 days."),
  ).toBeTruthy();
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

it("expands details and filters by the selected provider", async () => {
  const open = vi.fn();
  const cleaned = vi.fn();
  const view = render(
    <Suggestions
      scanId={7}
      provider="claude"
      busy={null}
      load={async () => result()}
      onOpenProject={open}
      onCleaned={cleaned}
    />,
  );

  expect(
    await screen.findByText("1 project grew the most in the last 30 days"),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /View details/ }));
  expect(screen.getByText("Grew the most in the last 30 days.")).toBeTruthy();
  expect(screen.queryByText("Not changed in more than 90 days.")).toBeNull();

  view.rerender(
    <Suggestions
      scanId={7}
      provider="all"
      busy={null}
      load={async () => result()}
      onOpenProject={open}
      onCleaned={cleaned}
    />,
  );
  const cta = await screen.findByRole("button", {
    name: /Review 2 conversations/,
  });
  expect(cta.getAttribute("aria-expanded")).toBe("true");
  expect(
    await screen.findByText("Not changed in more than 90 days."),
  ).toBeTruthy();

  fireEvent.click(cta);
  expect(cta.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText("Not changed in more than 90 days.")).toBeNull();
});

it("calls onOpenReview from the banner and renders filterable SuggestionDetail with multi-scope cleanup", async () => {
  const convA = "aaaaaaaa-0000-4000-8000-000000000001";
  const convB = "bbbbbbbb-0000-4000-8000-000000000002";
  const onOpenReview = vi.fn();
  const multi: Recommendations = {
    scanId: 7,
    count: 2,
    bytes: "5120",
    suggestions: [
      {
        kind: "largest",
        reason: "Among the 20 largest conversations.",
        reviewable: [
          {
            provider: "antigravity",
            project: "/work/coach-interview",
            conversationIds: [convA],
            bytes: "4096",
          },
          {
            provider: "codex",
            project: "/work/be-charts",
            conversationIds: [convB],
            bytes: "1024",
          },
        ],
        count: 2,
        bytes: "5120",
        held: {},
        heldCount: 0,
        heldBytes: "0",
        projects: [],
      },
    ],
  };

  render(
    <Suggestions
      scanId={7}
      totalBytes="10240"
      busy={null}
      load={async () => multi}
      onOpenProject={vi.fn()}
      onOpenReview={onOpenReview}
      onCleaned={vi.fn()}
    />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Review 2 conversations" }),
  );
  expect(onOpenReview).toHaveBeenCalledWith(multi);

  document.body.innerHTML = "";
  const entriesByProject: Record<string, Entry[]> = {
    "/work/coach-interview": [
      {
        provider: "antigravity",
        conversationId: convA,
        project: "/work/coach-interview",
        bytes: "4096",
        modifiedAt: 1_700_000_000,
        paths: ["/home/u/.gemini/antigravity/brain/conv-1"],
        archived: null,
        mapping: "recorded",
      },
    ],
    "/work/be-charts": [
      {
        provider: "codex",
        conversationId: convB,
        project: "/work/be-charts",
        bytes: "1024",
        modifiedAt: 1_699_000_000,
        paths: ["/home/u/.codex/sessions/conv-2.jsonl"],
        archived: null,
        mapping: "recorded",
      },
    ],
  };

  const onCleaned = vi.fn();
  render(
    <SuggestionDetail
      recommendations={multi}
      busy={null}
      heading={{ current: null }}
      loadPage={async (_scanId, group) => {
        const list = entriesByProject[group.project ?? ""] ?? [];
        return { entries: list, nextOffset: null, total: list.length };
      }}
      onOpenProject={vi.fn()}
      onCleaned={onCleaned}
    />,
  );

  expect(await screen.findByText("aaaaaaaa")).toBeTruthy();
  expect(screen.getByText("bbbbbbbb")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "be-charts (1)" }));
  expect(screen.queryByText("aaaaaaaa")).toBeNull();
  expect(screen.getByText("bbbbbbbb")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "All (2)" }));
  fireEvent.click(
    screen.getByRole("checkbox", { name: "Select all visible conversations" }),
  );

  tauri.on("plan_cleanup", ({ selection }: { selection: { provider: string } }) =>
    plan({
      planId: selection.provider === "antigravity" ? 11 : 12,
      provider: selection.provider as "antigravity" | "codex",
      count: 1,
      bytes: selection.provider === "antigravity" ? "4096" : "1024",
    }),
  );
  tauri.on("run_cleanup", {
    deleted: 1,
    bytes: "4096",
    failed: [],
    skipped: [],
    alsoRemoved: [],
    restored: [],
    backup: null,
  });

  fireEvent.click(screen.getByRole("button", { name: /Delete 2/ }));
  const del1 = await screen.findByRole("button", { name: "Delete" });
  await waitFor(() => expect(del1).toHaveProperty("disabled", false));
  fireEvent.click(del1);

  await waitFor(() => expect(tauri.callsTo("plan_cleanup")).toHaveLength(2));
  const del2 = await screen.findByRole("button", { name: "Delete" });
  await waitFor(() => expect(del2).toHaveProperty("disabled", false));
  fireEvent.click(del2);

  await waitFor(() => expect(onCleaned).toHaveBeenCalled());
  expect(tauri.callsTo("run_cleanup")).toHaveLength(2);
});

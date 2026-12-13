import { fireEvent, render, screen, waitFor } from "@testing-library/preact";
import { describe, expect, it, vi } from "vitest";
import { CleanupDialog } from "./features/cleanup/CleanupDialog";
import { RetentionDialog } from "./features/cleanup/RetentionDialog";
import type { CleanupPlan, CleanupReport, RetentionPlan } from "./inventory";
import { tauri } from "./test/tauri";

const selection = {
  scanId: 7,
  provider: "claude" as const,
  project: "/work/a",
  conversationIds: null,
};

const plan = (overrides: Partial<CleanupPlan> = {}): CleanupPlan => ({
  planId: 41,
  provider: "claude",
  count: 2,
  bytes: "2048",
  excluded: 0,
  excludedBytes: "0",
  pinned: 0,
  tool: null,
  blocker: null,
  ...overrides,
});

const report: CleanupReport = {
  deleted: 2,
  bytes: "2048",
  failed: [],
  skipped: [],
  alsoRemoved: [],
  restored: [],
  backup: { kind: "trash", name: "AgentTrim backup 1" },
};

const deleteButton = () => screen.getByRole("button", { name: "Delete" });

describe("CleanupDialog", () => {
  it("keeps Delete off until the reviewed plan arrives, then confirms it by ID once", async () => {
    const [pending] = [tauri.hold("plan_cleanup")];
    tauri.on("run_cleanup", report);
    const onDone = vi.fn();
    render(
      <CleanupDialog
        selection={selection}
        label="a"
        onClose={() => {}}
        onDone={onDone}
      />,
    );
    expect(deleteButton()).toHaveProperty("disabled", true);
    await waitFor(() => expect(pending.length).toBe(1));
    pending[0].resolve(plan());
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );

    fireEvent.click(deleteButton());
    fireEvent.click(screen.getByRole("button", { name: /Delet/ }));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith(report));
    expect(tauri.callsTo("run_cleanup")).toEqual([
      { command: "run_cleanup", args: { planId: 41, confirmPinned: false } },
    ]);
  });

  it("never enables Delete without a plan ID, as when every conversation is excluded", async () => {
    tauri.on(
      "plan_cleanup",
      plan({ planId: null, count: 0, excluded: 2, blocker: "excluded" }),
    );
    render(
      <CleanupDialog
        selection={selection}
        label="a"
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await screen.findByText(/each contains an\s+excluded path/);
    expect(deleteButton()).toHaveProperty("disabled", true);
  });

  it("shows an IPC error and stays disabled", async () => {
    tauri.on("plan_cleanup", () =>
      Promise.reject("Scan again, then select again."),
    );
    render(
      <CleanupDialog
        selection={selection}
        label="a"
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await screen.findByText("Scan again, then select again.");
    expect(deleteButton()).toHaveProperty("disabled", true);
  });

  it("asks for a new review after a confirmation fails", async () => {
    tauri.on("plan_cleanup", plan());
    tauri.on("run_cleanup", () =>
      Promise.reject(
        "This review is no longer current. Review the cleanup again.",
      ),
    );
    render(
      <CleanupDialog
        selection={selection}
        label="a"
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
    fireEvent.click(deleteButton());
    const again = await screen.findByRole("button", { name: "Review again" });
    expect(deleteButton()).toHaveProperty("disabled", true);
    fireEvent.click(again);
    await waitFor(() => expect(tauri.callsTo("plan_cleanup").length).toBe(2));
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
  });

  it("removes its progress listener when it unmounts mid-cleanup", async () => {
    tauri.on("plan_cleanup", plan());
    tauri.hold("run_cleanup");
    const view = render(
      <CleanupDialog
        selection={selection}
        label="a"
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
    fireEvent.click(deleteButton());
    await waitFor(() =>
      expect(tauri.listenerCount("cleanup:progress")).toBe(1),
    );
    tauri.emit("cleanup:progress", {
      done: 1,
      total: 2,
      currentId: "abcdef12-x",
    });
    await screen.findByText("abcdef12");
    view.unmount();
    expect(tauri.listenerCount("cleanup:progress")).toBe(0);
  });
});

const retention = (overrides: Partial<RetentionPlan> = {}): RetentionPlan => ({
  planId: 9,
  provider: "codex",
  count: 1,
  bytes: "1024",
  projects: [{ project: "/work/a", count: 1, bytes: "1024" }],
  entries: [],
  overCap: false,
  excluded: 0,
  excludedBytes: "0",
  blocker: null,
  providerAgeDays: null,
  ...overrides,
});

describe("RetentionDialog", () => {
  it("reviews instead of previewing and confirms the plan ID", async () => {
    tauri.on("review_retention", retention());
    tauri.on("run_retention", report);
    const onDone = vi.fn();
    render(
      <RetentionDialog
        provider="codex"
        scanId={3}
        onClose={() => {}}
        onDone={onDone}
      />,
    );
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
    fireEvent.click(deleteButton());
    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(tauri.callsTo("plan_retention")).toEqual([]);
    expect(tauri.callsTo("run_retention")[0].args).toEqual({ planId: 9 });
  });

  it("drops the old plan when the snapshot changes and ignores its late answer", async () => {
    const pending = tauri.hold("review_retention");
    const view = render(
      <RetentionDialog
        provider="codex"
        scanId={3}
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await waitFor(() => expect(pending.length).toBe(1));
    view.rerender(
      <RetentionDialog
        provider="codex"
        scanId={4}
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await waitFor(() => expect(pending.length).toBe(2));
    // The answer for snapshot 3 arrives after the switch: it must not enable Delete.
    pending[0].resolve(retention({ planId: 1 }));
    await new Promise((done) => setTimeout(done, 0));
    expect(deleteButton()).toHaveProperty("disabled", true);
    pending[1].resolve(retention({ planId: 2 }));
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
    tauri.on("run_retention", report);
    fireEvent.click(deleteButton());
    await waitFor(() => expect(tauri.callsTo("run_retention").length).toBe(1));
    expect(tauri.callsTo("run_retention")[0].args).toEqual({ planId: 2 });
  });

  it("keeps Delete off when nothing matches", async () => {
    tauri.on(
      "review_retention",
      retention({ planId: null, count: 0, projects: [] }),
    );
    render(
      <RetentionDialog
        provider="codex"
        scanId={3}
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await screen.findByText("Nothing matches this rule now.");
    expect(deleteButton()).toHaveProperty("disabled", true);
  });
});

describe("recovery after a failed confirmation", () => {
  it("keeps the plan when only the provider was busy", async () => {
    tauri.on("plan_cleanup", plan());
    let attempts = 0;
    tauri.on("run_cleanup", () => {
      attempts += 1;
      return attempts === 1
        ? Promise.reject({
            code: "providerBusy",
            message: "A cleanup is already running.",
            retryable: true,
          })
        : report;
    });
    const onDone = vi.fn();
    render(
      <CleanupDialog
        selection={selection}
        label="a"
        onClose={() => {}}
        onDone={onDone}
      />,
    );
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
    fireEvent.click(deleteButton());
    await screen.findByText("A cleanup is already running.");
    expect(screen.queryByRole("button", { name: "Review again" })).toBeNull();
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
    fireEvent.click(deleteButton());
    await waitFor(() => expect(onDone).toHaveBeenCalledWith(report));
    expect(tauri.callsTo("plan_cleanup").length).toBe(1);
    expect(tauri.callsTo("run_cleanup").map((call) => call.args)).toEqual([
      { planId: 41, confirmPinned: false },
      { planId: 41, confirmPinned: false },
    ]);
  });

  it("asks for a scan, not a review, when the snapshot changed", async () => {
    tauri.on("plan_cleanup", plan());
    tauri.on("run_cleanup", () =>
      Promise.reject({
        code: "sourceChanged",
        message: "This snapshot has been replaced. Scan again.",
        retryable: false,
      }),
    );
    render(
      <CleanupDialog
        selection={selection}
        label="a"
        onClose={() => {}}
        onDone={() => {}}
      />,
    );
    await waitFor(() =>
      expect(deleteButton()).toHaveProperty("disabled", false),
    );
    fireEvent.click(deleteButton());
    await screen.findByText("This snapshot has been replaced. Scan again.");
    expect(screen.queryByRole("button", { name: "Review again" })).toBeNull();
    expect(deleteButton()).toHaveProperty("disabled", true);
  });
});

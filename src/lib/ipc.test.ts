import { describe, expect, it } from "vitest";
import { tauri } from "../test/tauri";
import {
  listEntries,
  planCleanup,
  planRetention,
  reviewRetention,
  runCleanup,
  runRetention,
} from "./ipc";

describe("ipc", () => {
  it("sends the argument names the Rust commands expect", async () => {
    for (const command of [
      "list_entries",
      "plan_cleanup",
      "run_cleanup",
      "plan_retention",
      "review_retention",
      "run_retention",
    ])
      tauri.on(command, null);
    const group = {
      provider: "codex" as const,
      project: null,
      bytes: "1",
      count: 1,
      modifiedAt: null,
    };
    await listEntries(3, group, "size", 100);
    await planCleanup({
      scanId: 3,
      provider: "codex",
      project: null,
      conversationIds: ["a"],
    });
    await runCleanup(5);
    await planRetention(3, "claude");
    await reviewRetention(3, "claude", "/w");
    await runRetention(6);
    expect(tauri.calls).toEqual([
      {
        command: "list_entries",
        args: {
          query: {
            scanId: 3,
            provider: "codex",
            project: null,
            sort: "size",
            offset: 100,
          },
        },
      },
      {
        command: "plan_cleanup",
        args: {
          selection: {
            scanId: 3,
            provider: "codex",
            project: null,
            conversationIds: ["a"],
          },
        },
      },
      { command: "run_cleanup", args: { planId: 5, confirmPinned: false } },
      {
        command: "plan_retention",
        args: { scanId: 3, provider: "claude", project: null },
      },
      {
        command: "review_retention",
        args: { scanId: 3, provider: "claude", project: "/w" },
      },
      { command: "run_retention", args: { planId: 6 } },
    ]);
  });
});

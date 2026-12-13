import { act, renderHook, waitFor } from "@testing-library/preact";
import { describe, expect, it, vi } from "vitest";
import type { Progress, Snapshot } from "../inventory";
import { REFRESH_AFTER, type ScanDeps, useScan } from "./useScan";

const NOW = 1_800_000_000;

const snapshot = (scanId: number, finishedAt = NOW): Snapshot => ({
  scanId,
  scopeRevision: 0,
  finishedAt,
  bytes: "0",
  count: 0,
  partial: false,
  restored: false,
  groups: [],
  sources: [],
});

/** Fake IPC: startScan hands out IDs and keeps the progress callback for the test. */
function fakeDeps(published: Snapshot | null = snapshot(1)) {
  let send: (message: Progress) => void = () => {};
  let next = 1;
  const deps: ScanDeps = {
    startScan: vi.fn(async (onMessage) => {
      send = onMessage;
      return next++;
    }),
    getSnapshot: vi.fn(async () => published),
    cancelScan: vi.fn(async () => true),
    now: () => NOW,
  };
  return { deps, send: (message: Progress) => act(() => send(message)) };
}

const finished = (scanId: number, outcome: "complete" | "cancelled" | "failed" | "settingsChanged") =>
  ({ type: "finished", scanId, outcome, sources: [] }) as Progress;

describe("useScan", () => {
  it("accepts progress that arrives before startScan answers", async () => {
    const onNotice = vi.fn();
    const deps: ScanDeps = {
      startScan: vi.fn(async (onMessage) => {
        onMessage({ type: "observed", scanId: 1, provider: "codex", count: 5 });
        return 1;
      }),
      getSnapshot: vi.fn(async () => snapshot(1)),
      cancelScan: vi.fn(async () => true),
      now: () => NOW,
    };
    const { result } = renderHook(() => useScan({ deps, onNotice }));
    await act(() => result.current.scan());
    expect(result.current.scanning).toBe(true);
    expect(result.current.progress?.count).toBe(5);
  });

  it("publishes the new snapshot and ignores a late event from another scan", async () => {
    const { deps, send } = fakeDeps(snapshot(1));
    const onSnapshot = vi.fn();
    const { result } = renderHook(() => useScan({ deps, onNotice: vi.fn(), onSnapshot }));
    await act(() => result.current.scan());
    send({ type: "observed", scanId: 99, provider: "codex", count: 1 });
    expect(result.current.progress).toBeNull();
    send(finished(1, "complete"));
    await waitFor(() => expect(result.current.snapshot?.scanId).toBe(1));
    expect(result.current.scanning).toBe(false);
    expect(onSnapshot).toHaveBeenCalledTimes(1);
    // A message after the scan finished changes nothing.
    send({ type: "observed", scanId: 1, provider: "codex", count: 3 });
    expect(result.current.progress).toBeNull();
  });

  it("cancels the running scan and keeps the previous snapshot", async () => {
    const { deps, send } = fakeDeps(snapshot(1));
    const onNotice = vi.fn();
    const onCancelled = vi.fn();
    const { result } = renderHook(() => useScan({ deps, onNotice, onCancelled }));
    await act(async () => {
      await result.current.restore();
    });
    await act(() => result.current.scan());
    await act(() => result.current.cancel());
    expect(deps.cancelScan).toHaveBeenCalledWith(1);
    send(finished(1, "cancelled"));
    expect(result.current.snapshot?.scanId).toBe(1);
    expect(onNotice).toHaveBeenLastCalledWith({
      text: "Scan cancelled. Previous results are unchanged.",
      error: false,
    });
    expect(onCancelled).toHaveBeenCalled();
  });

  it("reports a scan that cannot start and keeps the snapshot", async () => {
    const { deps } = fakeDeps(snapshot(4));
    deps.startScan = vi.fn(async () => {
      throw "Wait for the cleanup to finish.";
    });
    const onNotice = vi.fn();
    const onSettled = vi.fn();
    const { result } = renderHook(() => useScan({ deps, onNotice, onSettled }));
    await act(async () => {
      await result.current.restore();
    });
    await act(() => result.current.scan());
    expect(result.current.scanning).toBe(false);
    expect(result.current.snapshot?.scanId).toBe(4);
    expect(onNotice).toHaveBeenLastCalledWith({ text: "Wait for the cleanup to finish.", error: true });
    expect(onSettled).toHaveBeenCalled();
    // A background scan stays quiet.
    onNotice.mockClear();
    await act(() => result.current.scan(null, true));
    expect(onNotice).not.toHaveBeenCalled();
  });

  it("says when the scan scope changed during a scan", async () => {
    const { deps, send } = fakeDeps();
    const onNotice = vi.fn();
    const { result } = renderHook(() => useScan({ deps, onNotice }));
    await act(() => result.current.scan());
    send(finished(1, "settingsChanged"));
    expect(onNotice).toHaveBeenLastCalledWith({
      text: "Scan scope changed. Start another scan to refresh results.",
      error: true,
    });
    expect(deps.getSnapshot).not.toHaveBeenCalled();
  });

  it("refreshes on focus only after 15 minutes and only when allowed", async () => {
    const { deps } = fakeDeps(snapshot(1, NOW - REFRESH_AFTER + 60));
    const { result, rerender } = renderHook(
      ({ allowed }: { allowed: boolean }) =>
        useScan({ deps, onNotice: vi.fn(), refreshOnFocus: allowed }),
      { initialProps: { allowed: true } },
    );
    await act(async () => {
      await result.current.restore();
    });
    await act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(deps.startScan).not.toHaveBeenCalled();

    deps.now = () => NOW + 60;
    rerender({ allowed: false });
    await act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(deps.startScan).not.toHaveBeenCalled();

    rerender({ allowed: true });
    await act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(deps.startScan).toHaveBeenCalledTimes(1);
  });
});

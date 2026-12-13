import { act, renderHook } from "@testing-library/preact";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CHECK_EVERY_MS, FIRST_CHECK_MS, useAutomation } from "./useAutomation";

/** Advances fake time and lets the effects it triggers run. */
async function tick(ms: number) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

describe("useAutomation", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("asks shortly after launch and then every 15 minutes", async () => {
    const check = vi.fn(async () => {});
    renderHook(() => useAutomation({ enabled: true, scanning: false, check, onError: vi.fn() }));
    await tick(FIRST_CHECK_MS);
    expect(check).toHaveBeenCalledTimes(1);
    await tick(CHECK_EVERY_MS);
    expect(check).toHaveBeenCalledTimes(2);
  });

  it("runs a check that came during a scan once, after the scan", async () => {
    const check = vi.fn(async () => {});
    const { rerender } = renderHook(
      ({ scanning }: { scanning: boolean }) =>
        useAutomation({ enabled: true, scanning, check, onError: vi.fn() }),
      { initialProps: { scanning: true } },
    );
    await tick(FIRST_CHECK_MS + 2 * CHECK_EVERY_MS);
    expect(check).not.toHaveBeenCalled();
    rerender({ scanning: false });
    await tick(0);
    expect(check).toHaveBeenCalledTimes(1);
  });

  it("stops its timers on unmount", async () => {
    const check = vi.fn(async () => {});
    const { unmount } = renderHook(() =>
      useAutomation({ enabled: true, scanning: false, check, onError: vi.fn() }),
    );
    unmount();
    await tick(FIRST_CHECK_MS + CHECK_EVERY_MS);
    expect(check).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  });

  it("reports a failed check", async () => {
    const onError = vi.fn();
    const { result } = renderHook(() =>
      useAutomation({
        enabled: false,
        scanning: false,
        check: () => Promise.reject("backend unavailable"),
        onError,
      }),
    );
    await act(async () => {
      result.current.request();
    });
    expect(onError).toHaveBeenCalledWith("backend unavailable");
  });
});

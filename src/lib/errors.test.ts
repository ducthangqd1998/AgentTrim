import { describe, expect, it } from "vitest";
import samples from "./ipc-error-samples.json";
import { IpcError, recovery, toIpcError } from "./errors";

describe("IPC errors", () => {
  it("reads the payloads Rust sends, the same samples its tests check", () => {
    for (const sample of samples) {
      const error = toIpcError(sample);
      expect(error).toBeInstanceOf(IpcError);
      expect({
        code: error.code,
        message: error.message,
        retryable: error.retryable,
      }).toEqual(sample);
      expect(String(error)).toBe(sample.message);
    }
  });

  it("maps codes to recovery actions without reading messages", () => {
    expect(recovery("planExpired")).toBe("review");
    expect(recovery("providerBusy")).toBe("retry");
    expect(recovery("sourceChanged")).toBe("rescan");
    expect(recovery("backupFailed")).toBe("review");
    expect(recovery("unknown")).toBe("review");
  });

  it("keeps unknown codes and plain strings usable", () => {
    const future = toIpcError({
      code: "diskOnFire",
      message: "Something new.",
      retryable: true,
    });
    expect(future.code).toBe("unknown");
    expect(future.retryable).toBe(true);
    const plain = toIpcError("Settings are unavailable.");
    expect(plain.code).toBe("unknown");
    expect(String(plain)).toBe("Settings are unavailable.");
    expect(toIpcError(undefined).code).toBe("unknown");
  });
});

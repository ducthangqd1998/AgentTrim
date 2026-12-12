// Errors from Tauri commands. Rust sends `{ code, message, retryable }` for commands whose
// failures the UI handles differently, and a plain string otherwise. Both become an
// `IpcError`; the UI decides what to do from `code`, never from the message text.

export type ErrorCode =
  "planExpired" | "sourceChanged" | "providerBusy" | "backupFailed" | "unknown";

const codes: readonly ErrorCode[] = [
  "planExpired",
  "sourceChanged",
  "providerBusy",
  "backupFailed",
  "unknown",
];

export class IpcError extends Error {
  readonly code: ErrorCode;
  readonly retryable: boolean;

  constructor(code: ErrorCode, message: string, retryable: boolean) {
    super(message);
    // An empty name makes String(error) the message alone, as existing notices expect.
    this.name = "";
    this.code = code;
    this.retryable = retryable;
  }
}

/** Any rejection from `invoke` as an `IpcError`. A code this build does not know is `unknown`. */
export function toIpcError(failure: unknown): IpcError {
  if (failure instanceof IpcError) return failure;
  if (typeof failure === "string")
    return new IpcError("unknown", failure, false);
  if (failure && typeof failure === "object" && "message" in failure) {
    const { code, message, retryable } = failure as Record<string, unknown>;
    const known = codes.includes(code as ErrorCode)
      ? (code as ErrorCode)
      : "unknown";
    return new IpcError(known, String(message), retryable === true);
  }
  return new IpcError("unknown", String(failure), false);
}

/** What a confirmation that failed with `code` should offer next. */
export type Recovery = "retry" | "review" | "rescan";

export function recovery(code: ErrorCode): Recovery {
  switch (code) {
    // Nothing was taken: the same reviewed plan can run once the scan or provider is free.
    case "providerBusy":
      return "retry";
    case "sourceChanged":
      return "rescan";
    default:
      return "review";
  }
}

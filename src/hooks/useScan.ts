// The scan lifecycle: start, progress, cancel, the saved snapshot, and refreshing when the
// window returns after a while. IPC and the clock come in through `deps`, so tests drive
// every order of events without a WebView.
import { useEffect, useRef, useState } from "preact/hooks";
import {
  cancelScan,
  getSnapshot,
  platform,
  platformNames,
  startScan,
} from "../inventory";
import type { Coverage, Progress, Snapshot } from "../inventory";

/** Seconds after which returning to the window refreshes results. */
export const REFRESH_AFTER = 15 * 60;

export type Notice = { text: string; error: boolean };
export type Observed = Extract<Progress, { type: "observed" }>;

export type ScanDeps = {
  startScan: (onMessage: (message: Progress) => void) => Promise<number>;
  getSnapshot: () => Promise<Snapshot | null>;
  cancelScan: (scanId: number) => Promise<boolean>;
  /** Seconds since the epoch. */
  now: () => number;
};

export const scanDeps: ScanDeps = {
  startScan,
  getSnapshot,
  cancelScan,
  now: () => Date.now() / 1000,
};

export type ScanOptions = {
  deps?: ScanDeps;
  /** Shows or clears the message line. */
  onNotice: (notice: Notice | null) => void;
  /** A new snapshot was published by a scan. */
  onSnapshot?: (snapshot: Snapshot | null) => void;
  /** Any scan ended, however it ended. */
  onSettled?: () => void;
  /** The user's scan was cancelled. */
  onCancelled?: () => void;
  /** Whether returning to the window may start a background scan now. */
  refreshOnFocus?: boolean;
};

export function useScan({
  deps = scanDeps,
  onNotice,
  onSnapshot,
  onSettled,
  onCancelled,
  refreshOnFocus = false,
}: ScanOptions) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState<Observed | null>(null);
  const [failure, setFailure] = useState<Coverage[]>([]);
  const active = useRef<number | null>(null);
  const latest = useRef({ onNotice, onSnapshot, onSettled, onCancelled, deps });
  latest.current = { onNotice, onSnapshot, onSettled, onCancelled, deps };

  /** Loads the snapshot the backend holds, such as one saved by an earlier session. */
  async function restore() {
    const next = await latest.current.deps.getSnapshot();
    setSnapshot(next);
    return next;
  }

  /**
   * Starts a scan. `after` keeps a message, such as a cleanup result, on screen. A
   * background scan, started by AgentTrim rather than the user, leaves the current message
   * alone and stays quiet when it cannot start, for example during a cleanup.
   */
  async function scan(after: Notice | null = null, background = false) {
    const { deps, onNotice } = latest.current;
    setFailure([]);
    if (!background) onNotice(after);
    setScanning(true);
    setProgress(null);
    active.current = null;
    let finished = false;
    try {
      const id = await deps.startScan((message) => {
        // Progress can arrive before startScan resolves; after that, only this scan's
        // messages count, and nothing after it finished.
        if (finished || (active.current !== null && active.current !== message.scanId))
          return;
        active.current = message.scanId;
        if (message.type === "observed") {
          setProgress(message);
          return;
        }
        finished = true;
        active.current = null;
        setScanning(false);
        setProgress(null);
        const handlers = latest.current;
        handlers.onSettled?.();
        if (message.outcome === "complete" || message.outcome === "partial") {
          void handlers.deps
            .getSnapshot()
            .then((next) => {
              setSnapshot((old) => (old && next && old.scanId > next.scanId ? old : next));
              handlers.onSnapshot?.(next);
            })
            .catch((error) => handlers.onNotice({ text: String(error), error: true }));
          return;
        }
        // Cancelled or failed: the previous snapshot stays.
        setFailure(message.sources);
        const cancelled = message.outcome === "cancelled";
        const unsupported =
          message.sources.length > 0 &&
          message.sources.every((source) => "unsupportedPlatform" in source.issues);
        const text = cancelled
          ? "Scan cancelled. Previous results are unchanged."
          : message.outcome === "settingsChanged"
            ? "Scan scope changed. Start another scan to refresh results."
            : unsupported
              ? `Scanning is not supported on ${platformNames[platform]}. It runs on macOS, Windows, and Linux.`
              : "No enabled source could be scanned. Review your source folders.";
        handlers.onNotice({ text, error: !cancelled });
        if (cancelled) handlers.onCancelled?.();
      });
      if (!finished) active.current = id;
    } catch (error) {
      setScanning(false);
      latest.current.onSettled?.();
      if (!background) latest.current.onNotice({ text: String(error), error: true });
    }
  }

  async function cancel() {
    if (active.current === null) return;
    try {
      await latest.current.deps.cancelScan(active.current);
    } catch (error) {
      latest.current.onNotice({ text: String(error), error: true });
    }
  }

  // Coming back to the window after a while refreshes results, as opening it does.
  const onFocus = useRef(() => {});
  onFocus.current = () => {
    if (!refreshOnFocus || scanning) return;
    const now = latest.current.deps.now();
    if (snapshot && now - snapshot.finishedAt < REFRESH_AFTER) return;
    void scan(null, true);
  };
  useEffect(() => {
    const listener = () => onFocus.current();
    window.addEventListener("focus", listener);
    return () => window.removeEventListener("focus", listener);
  }, []);

  return {
    snapshot,
    setSnapshot,
    scanning,
    progress,
    failure,
    setFailure,
    scan,
    cancel,
    restore,
  };
}

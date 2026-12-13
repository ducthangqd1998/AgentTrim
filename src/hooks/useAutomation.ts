// Scheduled cleanup checks: once shortly after launch, then every 15 minutes. The backend
// decides whether a run is due; this hook only decides when to ask. A check that comes
// while a scan runs waits for the scan to end, and runs once however many came meanwhile.
import { useEffect, useRef } from "preact/hooks";

export const FIRST_CHECK_MS = 3000;
export const CHECK_EVERY_MS = 15 * 60 * 1000;

export type AutomationOptions = {
  /** Whether checks run at all, as on a desktop that can scan. */
  enabled: boolean;
  /** A scan is running; checks wait for it. */
  scanning: boolean;
  /** Asks the backend and reports the result. */
  check: () => Promise<void>;
  /** Reports a check that failed. */
  onError: (error: unknown) => void;
};

export function useAutomation({ enabled, scanning, check, onError }: AutomationOptions) {
  const pending = useRef(false);
  const latest = useRef({ scanning, check, onError });
  latest.current = { scanning, check, onError };

  async function run() {
    try {
      await latest.current.check();
    } catch (error) {
      latest.current.onError(error);
    }
  }

  /** Checks now, or as soon as the running scan ends. */
  function request() {
    if (latest.current.scanning) {
      pending.current = true;
      return;
    }
    void run();
  }

  useEffect(() => {
    if (!scanning && pending.current) {
      pending.current = false;
      void run();
    }
  }, [scanning]);

  useEffect(() => {
    if (!enabled) return;
    const first = setTimeout(request, FIRST_CHECK_MS);
    const every = setInterval(request, CHECK_EVERY_MS);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, [enabled]);

  return { request };
}

// Progress events of the running cleanup. The listener is removed when cleanup stops or
// the component unmounts, even if the listener was still being registered.
import { useEffect, useState } from "preact/hooks";
import { listenCleanupProgress } from "../inventory";
import type { CleanupProgress } from "../inventory";

export function useCleanupProgress(running: boolean) {
  const [progress, setProgress] = useState<CleanupProgress | null>(null);
  useEffect(() => {
    if (!running) {
      setProgress(null);
      return;
    }
    let active = true;
    let unlisten: (() => void) | undefined;
    void listenCleanupProgress((next) => {
      if (active) setProgress(next);
    }).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [running]);
  return progress;
}

import type { CleanupProgress } from "../inventory";

export function CleanupProgressBar({
  progress,
}: {
  progress: CleanupProgress;
}) {
  const pct = Math.round((progress.done / Math.max(progress.total, 1)) * 100);
  return (
    <div class="sheet-progress" aria-live="polite">
      <div class="sheet-progress-track">
        <div class="sheet-progress-fill" style={{ width: `${pct}%` }} />
      </div>
      <div class="sheet-progress-label">
        <span>
          {progress.currentId ? (
            <>
              Deleting <code>{progress.currentId.slice(0, 8)}</code>
            </>
          ) : (
            "Backing up…"
          )}
        </span>
        <span>
          {progress.done.toLocaleString()} / {progress.total.toLocaleString()}
        </span>
      </div>
    </div>
  );
}

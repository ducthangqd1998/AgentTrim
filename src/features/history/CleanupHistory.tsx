import { useEffect, useRef, useState } from "preact/hooks";
import { CircleAlert, FolderOpen } from "lucide-preact";
import {
  RUNS_PAGE,
  formatDate,
  formatSize,
  listCleanupRuns,
  providerNames,
  revealCleanupBackup,
  sampleRuns,
  toIpcError,
} from "../../inventory";
import type { CleanupRun, CleanupTrigger } from "../../inventory";
import { ProviderIcon } from "../../components/ProviderIcon";

const triggerNames: Record<CleanupTrigger, string> = {
  manual: "Manual cleanup",
  rule: "Rule review",
  schedule: "Scheduled rules",
};

/** Every cleanup AgentTrim ran, newest first, and where each one's backup went. */
export function CleanupHistory({
  demo,
  list,
  reveal,
}: {
  demo: boolean;
  list?: (before: number | null) => Promise<CleanupRun[]>;
  reveal?: (runId: number) => Promise<void>;
}) {
  const fallback = demo
    ? async (before: number | null) =>
        sampleRuns.filter((run) => before === null || run.id < before)
    : listCleanupRuns;
  const lister = useRef(list ?? fallback);
  lister.current = list ?? fallback;
  const revealer = reveal ?? (demo ? async () => {} : revealCleanupBackup);
  const [runs, setRuns] = useState<CleanupRun[] | null>(null);
  const [more, setMore] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [revealError, setRevealError] = useState<{
    id: number;
    message: string;
  } | null>(null);

  async function load(before: number | null) {
    setLoading(true);
    setError(null);
    try {
      const page = await lister.current(before);
      setRuns((current) =>
        before === null ? page : [...(current ?? []), ...page],
      );
      setMore(page.length === RUNS_PAGE);
    } catch (failure) {
      setError(toIpcError(failure).message);
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void load(null);
  }, [demo]);

  return (
    <section class="settings-block history-block" aria-labelledby="runs-title">
      <h2 id="runs-title">Cleanup history</h2>
      <div class="settings-card history-runs-card">
        <div class="history-card">
          {error && (
            <div class="inline-alert warning" role="status">
              <CircleAlert size={14} aria-hidden="true" />
              <span>{error}</span>
            </div>
          )}
          {runs === null ? (
            !error && <p class="muted-caption">Loading cleanups…</p>
          ) : runs.length === 0 ? (
            <p class="muted-caption">No cleanups yet.</p>
          ) : (
            <ul class="run-list">
              {runs.map((run) => (
                <li key={run.id} class="run-row">
                  <div class="run-main">
                    <ProviderIcon provider={run.provider} />
                    <div>
                      <strong>
                        {triggerNames[run.trigger]} ·{" "}
                        {providerNames[run.provider]}
                      </strong>
                      <p class="muted-caption">{formatDate(run.at)}</p>
                    </div>
                  </div>
                  <p class="run-counts">
                    {run.deleted.toLocaleString()}{" "}
                    {run.deleted === 1 ? "conversation" : "conversations"} removed
                    {run.failed > 0 && `, ${run.failed.toLocaleString()} failed`}
                    {run.skipped > 0 &&
                      `, ${run.skipped.toLocaleString()} left alone`}
                    {" · "}
                    <span title="Size of the conversations moved. Disk space returns when the backup is deleted or the Trash is emptied.">
                      {formatSize(run.bytes)} moved to backup
                    </span>
                  </p>
                  <div class="run-backup">
                    {run.backup === null ? (
                      <span class="muted-caption">No backup recorded.</span>
                    ) : run.backup.kind === "trash" ? (
                      <span class="muted-caption">
                        In the Trash as “{run.backup.name}”.
                      </span>
                    ) : (
                      <>
                        <span class="muted-caption">
                          In a backup folder in AgentTrim's data folder.
                        </span>
                        <button
                          type="button"
                          class="link-btn"
                          onClick={async () => {
                            setRevealError(null);
                            try {
                              await revealer(run.id);
                            } catch (failure) {
                              setRevealError({
                                id: run.id,
                                message: toIpcError(failure).message,
                              });
                            }
                          }}
                        >
                          <FolderOpen size={13} aria-hidden="true" /> Show backup
                        </button>
                      </>
                    )}
                    {revealError?.id === run.id && (
                      <span class="feedback-error" role="alert">
                        {revealError.message}
                      </span>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )}
          {more && runs && (
            <button
              type="button"
              class="pill-btn"
              disabled={loading}
              onClick={() => void load(runs[runs.length - 1].id)}
            >
              {loading ? "Loading…" : "Show older"}
            </button>
          )}
        </div>
        <p class="history-card-footer">
          Sizes are what each cleanup moved into its backup. Disk space comes
          back once you empty the Trash or delete the backup folder.
        </p>
      </div>
    </section>
  );
}

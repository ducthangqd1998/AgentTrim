import { useEffect, useId, useRef, useState } from "preact/hooks";
import { CircleAlert, Trash2 } from "lucide-preact";
import {
  KEEP_NEWEST,
  formatDate,
  formatSize,
  shortPath,
  providerNames,
  reviewRetention,
  runRetention,
} from "../../inventory";
import { recovery, toIpcError } from "../../lib/errors";
import type { CleanupReport, Provider, RetentionPlan } from "../../inventory";
import { CleanupProgressBar } from "../../components/CleanupProgressBar";
import { useCleanupProgress } from "../../hooks/useCleanupProgress";
import { ExcludedNote } from "./CleanupDialog";

export function RetentionDialog({
  provider,
  project,
  scanId,
  onClose,
  onDone,
}: {
  provider: Provider;
  project?: string;
  scanId: number;
  onClose: () => void;
  onDone: (report: CleanupReport) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const [plan, setPlan] = useState<RetentionPlan | null>(null);
  const [error, setError] = useState("");
  const [running, setRunning] = useState(false);
  /** Bumped to review again after a confirmation failed and used up the plan. */
  const [review, setReview] = useState(0);
  const [stale, setStale] = useState(false);
  const progress = useCleanupProgress(running);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  useEffect(() => {
    // A new snapshot, provider or project drops the old plan at once: Delete stays off
    // until the list for the new one arrives, and a late answer for the old one is ignored.
    setPlan(null);
    setError("");
    setStale(false);
    let live = true;
    reviewRetention(scanId, provider, project)
      .then((next) => live && setPlan(next))
      .catch((failure) => live && setError(String(failure)));
    return () => {
      live = false;
    };
  }, [scanId, provider, project, review]);

  async function confirm() {
    if (!plan || plan.planId === null || running) return;
    const planId = plan.planId;
    setRunning(true);
    setError("");
    try {
      onDone(await runRetention(planId));
    } catch (failure) {
      const error = toIpcError(failure);
      setError(error.message);
      setRunning(false);
      // A busy scan or provider took nothing: the same plan can run again. Otherwise the
      // plan is used up or outdated, and only a new review, or a new scan, can follow.
      const next = recovery(error.code);
      if (next !== "retry") {
        setPlan(null);
        setStale(next === "review");
      }
    }
  }

  const name = providerNames[provider];
  const count = plan?.count ?? 0;
  const shown = plan?.projects.slice(0, 5) ?? [];
  const more = (plan?.projects.length ?? 0) - shown.length;
  return (
    <dialog
      ref={dialog}
      class="sheet"
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        if (!running) onClose();
      }}
    >
      <div class="sheet-head">
        <div class="sheet-icon" aria-hidden="true">
          <Trash2 size={18} />
        </div>
        <div>
          <h2 id={titleId}>
            {plan
              ? `Delete ${count.toLocaleString()} ${count === 1 ? "conversation" : "conversations"}?`
              : "Checking rule…"}
          </h2>
          {plan && count > 0 && (
            <p class="sheet-sub">
              <strong>{formatSize(plan.bytes)}</strong> · {name}
              {project ? ` · ${shortPath(project).split(/[\\/]/).pop()}` : ""}
            </p>
          )}
        </div>
      </div>
      {plan && count > 0 && (
        <>
          {!project && shown.length > 0 && (
            <ul class="sheet-projects" aria-label="Affected projects">
              {shown.map((item) => (
                <li key={item.project ?? ""}>
                  <bdi class="sheet-project-name">
                    {item.project ? shortPath(item.project) : "Unassigned"}
                  </bdi>
                  <span class="num">
                    {item.count.toLocaleString()} · {formatSize(item.bytes)}
                  </span>
                </li>
              ))}
              {more > 0 && (
                <li class="sheet-projects-more">
                  and {more.toLocaleString()} more{" "}
                  {more === 1 ? "project" : "projects"}
                </li>
              )}
            </ul>
          )}
          {project && plan.entries.length > 0 && (
            <ul class="sheet-entries" aria-label="Conversations to delete">
              {plan.entries.map((item) => (
                <li key={item.conversationId}>
                  <span class="sheet-entry-id">
                    {item.conversationId.slice(0, 8)}
                  </span>
                  <span class="sheet-entry-date">
                    {item.modifiedAt ? formatDate(item.modifiedAt) : "Unknown"}
                  </span>
                  <span class="num">{formatSize(item.bytes)}</span>
                </li>
              ))}
            </ul>
          )}
          <p class="sheet-note">
            Moves to Trash · Keeps {KEEP_NEWEST} newest per project & last 24h.
          </p>
        </>
      )}
      {running && (
        <CleanupProgressBar
          progress={progress ?? { done: 0, total: count, currentId: "" }}
        />
      )}
      {plan && count === 0 && (
        <p class="sheet-note">Nothing matches this rule now.</p>
      )}
      {plan && plan.excluded > 0 && (
        <ExcludedNote count={plan.excluded} bytes={plan.excludedBytes} />
      )}
      {plan?.blocker && (
        <p class="sheet-alert" role="alert">
          <CircleAlert size={13} aria-hidden="true" />
          <span>{plan.blocker}</span>
        </p>
      )}
      {error && (
        <p class="sheet-alert" role="alert">
          <CircleAlert size={13} aria-hidden="true" />
          <span>{error}</span>
        </p>
      )}
      <div class="sheet-actions">
        {stale && (
          <button
            type="button"
            class="tb-btn"
            disabled={running}
            onClick={() => setReview((value) => value + 1)}
          >
            Review again
          </button>
        )}
        <button
          type="button"
          class="tb-btn"
          disabled={running}
          onClick={onClose}
          autoFocus
        >
          Cancel
        </button>
        <button
          type="button"
          class="tb-btn destructive"
          disabled={
            !plan || !count || plan.planId === null || !!plan.blocker || running
          }
          onClick={() => void confirm()}
        >
          {running ? (
            <>
              <span class="spinner" aria-hidden="true" /> Deleting…
            </>
          ) : (
            "Delete"
          )}
        </button>
      </div>
    </dialog>
  );
}

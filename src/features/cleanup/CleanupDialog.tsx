import { useEffect, useId, useRef, useState } from "preact/hooks";
import { CircleAlert, Trash2 } from "lucide-preact";
import {
  formatSize,
  planCleanup,
  providerNames,
  runCleanup,
} from "../../inventory";
import { recovery, toIpcError } from "../../lib/errors";
import { CleanupProgressBar } from "../../components/CleanupProgressBar";
import { useCleanupProgress } from "../../hooks/useCleanupProgress";
import type {
  CleanupPlan,
  CleanupReport,
  CleanupSelection,
} from "../../inventory";

/** Conversations a cleanup leaves alone because they hold an excluded path. */
export function ExcludedNote({
  count,
  bytes,
}: {
  count: number;
  bytes: string;
}) {
  return (
    <p class="sheet-note">
      {count.toLocaleString()}{" "}
      {count === 1 ? "conversation is" : "conversations are"} kept (
      {formatSize(bytes)}): {count === 1 ? "it contains" : "each contains"} an
      excluded path. Totals above leave {count === 1 ? "it" : "them"} out.
    </p>
  );
}

export function CleanupDialog({
  selection,
  label,
  onClose,
  onDone,
}: {
  selection: CleanupSelection;
  label: string;
  onClose: () => void;
  onDone: (report: CleanupReport) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const [plan, setPlan] = useState<CleanupPlan | null>(null);
  const [error, setError] = useState("");
  const [running, setRunning] = useState(false);
  /** Bumped to review again after a confirmation failed and used up the plan. */
  const [review, setReview] = useState(0);
  const [stale, setStale] = useState(false);
  /** The separate consent to delete pinned conversations; Rust checks it too. */
  const [pinsConfirmed, setPinsConfirmed] = useState(false);
  const progress = useCleanupProgress(running);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  useEffect(() => {
    // A new selection or review drops the old plan first, so Delete is never enabled for a
    // list the user has not seen.
    setPlan(null);
    setError("");
    setStale(false);
    setPinsConfirmed(false);
    let live = true;
    planCleanup(selection)
      .then((next) => live && setPlan(next))
      .catch((failure) => live && setError(String(failure)));
    return () => {
      live = false;
    };
  }, [selection, review]);

  async function confirm() {
    if (!plan || plan.planId === null || running) return;
    const planId = plan.planId;
    setRunning(true);
    setError("");
    try {
      onDone(await runCleanup(planId, pinsConfirmed));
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

  const provider = providerNames[selection.provider];
  const count = plan?.count ?? selection.conversationIds?.length ?? 0;
  const noun = count === 1 ? "conversation" : "conversations";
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
              ? `Delete ${count.toLocaleString()} ${noun}?`
              : "Preparing cleanup…"}
          </h2>
          {plan && (
            <p class="sheet-sub">
              <strong>{formatSize(plan.bytes)}</strong> · {provider} · {label}
            </p>
          )}
        </div>
      </div>
      {plan && (
        <p class="sheet-note">
          {selection.provider === "claude"
            ? "Moves session files to Trash; open sessions are skipped."
            : selection.provider === "codex"
              ? "Backup goes to Trash. Codex also deletes subagent threads; they are backed up too."
              : "Backup goes to Trash."}
        </p>
      )}
      {plan && plan.excluded > 0 && (
        <ExcludedNote count={plan.excluded} bytes={plan.excludedBytes} />
      )}
      {plan && plan.pinned > 0 && (
        <label class="sheet-confirm">
          <input
            type="checkbox"
            checked={pinsConfirmed}
            disabled={running}
            onChange={(event) => setPinsConfirmed(event.currentTarget.checked)}
          />
          <span>
            Also delete {plan.pinned.toLocaleString()} pinned{" "}
            {plan.pinned === 1 ? "conversation" : "conversations"}
          </span>
        </label>
      )}
      {running && (
        <CleanupProgressBar
          progress={progress ?? { done: 0, total: count, currentId: "" }}
        />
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
            !plan ||
            plan.planId === null ||
            !!plan.blocker ||
            running ||
            (plan.pinned > 0 && !pinsConfirmed)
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

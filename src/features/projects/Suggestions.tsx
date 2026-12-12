import { useEffect, useState } from "preact/hooks";
import { CircleAlert, Lightbulb } from "lucide-preact";
import {
  formatSize,
  getRecommendations,
  groupName,
  providerNames,
  toIpcError,
} from "../../inventory";
import type {
  CleanupReport,
  CleanupSelection,
  Hold,
  Provider,
  Recommendations,
} from "../../inventory";
import { ProviderIcon } from "../../components/ProviderIcon";
import { CleanupDialog } from "../cleanup/CleanupDialog";

export const holdNames: Record<Hold, string> = {
  excluded: "hold an excluded path",
  keptProject: "are in a project you keep",
  maybeKept: "have no project and may belong to one you keep",
  unclearOrigin: "could not be matched with certainty",
  noDate: "have no modification date",
  recent: "changed in the last 24 hours",
  unexpectedId: "have an ID the provider does not accept",
  readOnly: "belong to a provider AgentTrim only measures",
  informational: "are shown for context",
};

/** Suggestions of what to review, each with its reason. Review opens a new reviewed plan;
 * nothing is deleted until that plan is confirmed. */
export function Suggestions({
  scanId,
  busy,
  load = getRecommendations,
  onOpenProject,
  onCleaned,
}: {
  scanId: number;
  /** Why reviewing is unavailable now, such as a scan in progress. */
  busy: string | null;
  load?: (scanId: number) => Promise<Recommendations>;
  onOpenProject: (provider: Provider, project: string | null) => void;
  onCleaned: (report: CleanupReport) => void;
}) {
  const [result, setResult] = useState<Recommendations | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [review, setReview] = useState<{
    selection: CleanupSelection;
    label: string;
  } | null>(null);

  useEffect(() => {
    let live = true;
    setResult(null);
    setError(null);
    load(scanId).then(
      (next) => live && setResult(next),
      (failure: unknown) => live && setError(toIpcError(failure).message),
    );
    return () => {
      live = false;
    };
  }, [scanId]);

  if (error)
    return (
      <div class="inline-alert warning" role="status">
        <CircleAlert size={14} aria-hidden="true" />
        <span>Suggestions are unavailable: {error}</span>
      </div>
    );
  if (!result) return null;

  return (
    <section class="suggestions" aria-labelledby="suggestions-title">
      <div class="section-bar">
        <h2 id="suggestions-title">
          <Lightbulb size={13} aria-hidden="true" /> Suggestions
        </h2>
        {result.count > 0 && (
          <span class="section-meta">
            {result.count.toLocaleString()} to review ·{" "}
            {formatSize(result.bytes)}
          </span>
        )}
      </div>
      {result.suggestions.length === 0 ? (
        <p class="muted-caption">Nothing stands out in this scan.</p>
      ) : (
        <ul class="suggestion-list">
          {result.suggestions.map((suggestion) => (
            <li key={suggestion.kind} class="suggestion">
              <p class="suggestion-reason">
                <strong>{suggestion.reason}</strong>
                <span class="muted-caption">
                  {suggestion.count > 0
                    ? `${suggestion.count.toLocaleString()} ${suggestion.count === 1 ? "conversation" : "conversations"} · ${formatSize(suggestion.bytes)} logical size`
                    : "Nothing here can be reviewed for deletion."}
                </span>
              </p>
              {suggestion.reviewable.length > 0 && (
                <ul class="suggestion-scopes">
                  {suggestion.reviewable.map((scope) => {
                    const name = groupName(scope.project);
                    const label = `${providerNames[scope.provider]} · ${name}`;
                    return (
                      <li key={`${scope.provider}:${scope.project ?? ""}`}>
                        <ProviderIcon provider={scope.provider} />
                        <span class="suggestion-name">{label}</span>
                        <span class="muted-caption">
                          {scope.conversationIds.length.toLocaleString()} ·{" "}
                          {formatSize(scope.bytes)}
                        </span>
                        <button
                          type="button"
                          class="pill-btn"
                          disabled={busy !== null}
                          title={busy ?? undefined}
                          aria-label={`Review ${scope.conversationIds.length} from ${label}`}
                          onClick={() =>
                            setReview({
                              label: name,
                              selection: {
                                scanId: result.scanId,
                                provider: scope.provider,
                                project: scope.project,
                                conversationIds: scope.conversationIds,
                              },
                            })
                          }
                        >
                          Review
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
              {suggestion.kind === "growing" &&
                suggestion.projects.length > 0 && (
                  <ul class="suggestion-scopes">
                    {suggestion.projects.map(([provider, project]) => (
                      <li key={`${provider}:${project ?? ""}`}>
                        <ProviderIcon provider={provider} />
                        <button
                          type="button"
                          class="link-btn"
                          onClick={() => onOpenProject(provider, project)}
                        >
                          {providerNames[provider]} · {groupName(project)}
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              {suggestion.heldCount > 0 && suggestion.kind !== "growing" && (
                <p class="muted-caption">
                  View only: {suggestion.heldCount.toLocaleString()} (
                  {formatSize(suggestion.heldBytes)}) that{" "}
                  {Object.entries(suggestion.held)
                    .map(
                      ([hold, count]) => `${count} ${holdNames[hold as Hold]}`,
                    )
                    .join(", ")}
                  .
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
      {review && (
        <CleanupDialog
          selection={review.selection}
          label={review.label}
          onClose={() => setReview(null)}
          onDone={(report) => {
            setReview(null);
            onCleaned(report);
          }}
        />
      )}
    </section>
  );
}

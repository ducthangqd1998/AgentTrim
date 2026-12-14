import { useEffect, useState } from "preact/hooks";
import { ChevronDown, CircleAlert, Lightbulb } from "lucide-preact";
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
  Suggestion,
  SuggestionScope,
} from "../../inventory";
import { ProviderIcon } from "../../components/ProviderIcon";
import { CleanupDialog } from "../cleanup/CleanupDialog";

export function formatHeld(suggestion: Suggestion): string {
  const details = Object.entries(suggestion.held)
    .map(([hold, count]) => `${count} ${holdNames[hold as Hold]}`)
    .join(", ");
  return `View only (${formatSize(suggestion.heldBytes)}): ${details}.`;
}

function storageShareLabel(bytes: string, totalBytes?: string): string | null {
  if (!totalBytes) return null;
  const part = BigInt(bytes);
  const whole = BigInt(totalBytes);
  if (part <= 0n || whole <= 0n) return null;
  const pct = Number((part * 100n) / whole);
  return pct < 1 ? "less than 1% of all storage" : `about ${pct}% of all storage`;
}

function bannerHeadline(
  actionable: Suggestion[],
  totalCount: number,
  totalBytes: string,
): string {
  const unit = totalCount === 1 ? "conversation" : "conversations";
  if (actionable.length === 1 && actionable[0].kind === "largest") {
    const verb = totalCount === 1 ? "uses" : "use";
    return `${totalCount.toLocaleString()} largest ${unit} ${verb} ${formatSize(totalBytes)}`;
  }
  if (actionable.length === 1 && totalCount > 0) {
    return `${totalCount.toLocaleString()} ${unit} (${formatSize(totalBytes)}) — ${actionable[0].reason.replace(/\.$/, "")}`;
  }
  if (totalCount > 0) {
    return `${totalCount.toLocaleString()} ${unit} to review use ${formatSize(totalBytes)}`;
  }
  const growingCount = actionable.reduce(
    (sum, s) => sum + (s.kind === "growing" ? s.projects.length : 0),
    0,
  );
  return `${growingCount} ${growingCount === 1 ? "project" : "projects"} grew the most in the last 30 days`;
}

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

/** Suggestions of what to review, shown as a compact callout banner above Projects.
 * Expanding or reviewing opens a new reviewed plan; nothing is deleted until confirmed. */
export function Suggestions({
  scanId,
  totalBytes: scanBytes,
  provider = "all",
  busy,
  load = getRecommendations,
  onOpenProject,
  onOpenReview,
  onCleaned,
}: {
  scanId: number;
  /** Total logical bytes in the scan, used to show what share a suggestion represents. */
  totalBytes?: string;
  /** Active provider filter from the storage summary, if any. */
  provider?: Provider | "all";
  /** Why reviewing is unavailable now, such as a scan in progress. */
  busy: string | null;
  load?: (scanId: number) => Promise<Recommendations>;
  onOpenProject: (provider: Provider, project: string | null) => void;
  /** Opens the full-page reviewable conversation list when provided. */
  onOpenReview?: (recommendations: Recommendations) => void;
  onCleaned: (report: CleanupReport) => void;
}) {
  const [result, setResult] = useState<Recommendations | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [review, setReview] = useState<{
    selection: CleanupSelection;
    label: string;
  } | null>(null);

  useEffect(() => {
    let live = true;
    setResult(null);
    setError(null);
    setExpanded(false);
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

  const filtered = result.suggestions.map((suggestion) => {
    if (provider === "all") return suggestion;
    const reviewable = suggestion.reviewable.filter(
      (scope) => scope.provider === provider,
    );
    const projects = suggestion.projects.filter(([p]) => p === provider);
    const count = reviewable.reduce(
      (sum, scope) => sum + scope.conversationIds.length,
      0,
    );
    const bytes = reviewable
      .reduce((sum, scope) => sum + BigInt(scope.bytes), 0n)
      .toString();
    return { ...suggestion, reviewable, projects, count, bytes };
  });

  const actionable = filtered.filter(
    (s) =>
      s.reviewable.length > 0 || (s.kind === "growing" && s.projects.length > 0),
  );
  const referenceOnly =
    provider === "all"
      ? filtered.filter(
          (s) =>
            s.reviewable.length === 0 &&
            !(s.kind === "growing" && s.projects.length > 0),
        )
      : [];

  const totalCount =
    provider === "all"
      ? result.count
      : actionable.reduce((sum, s) => sum + s.count, 0);
  const totalBytes =
    provider === "all"
      ? result.bytes
      : actionable
          .reduce((sum, s) => sum + BigInt(s.bytes), 0n)
          .toString();

  const allScopes: SuggestionScope[] = actionable.flatMap((s) => s.reviewable);
  const hasDetails =
    allScopes.length > 1 ||
    actionable.some((s) => s.kind === "growing" && s.projects.length > 0) ||
    actionable.some((s) => s.heldCount > 0 && s.kind !== "growing") ||
    referenceOnly.length > 0;
  const directScope =
    !onOpenReview && !hasDetails && allScopes.length === 1
      ? allScopes[0]
      : null;
  const shareText =
    totalCount > 0 ? storageShareLabel(totalBytes, scanBytes) : null;

  function openScope(scope: SuggestionScope) {
    if (!result) return;
    setReview({
      label: groupName(scope.project),
      selection: {
        scanId: result.scanId,
        provider: scope.provider,
        project: scope.project,
        conversationIds: scope.conversationIds,
      },
    });
  }

  if (result.suggestions.length === 0) {
    return (
      <section class="suggestions" aria-label="Suggestions">
        <p class="suggestion-empty muted-caption">
          Nothing stands out in this scan.
        </p>
      </section>
    );
  }

  if (actionable.length === 0 && referenceOnly.length === 0) {
    return (
      <section class="suggestions" aria-label="Suggestions">
        <p class="suggestion-empty muted-caption">
          No suggestions for{" "}
          {provider !== "all" ? providerNames[provider] : "this filter"}.
        </p>
      </section>
    );
  }

  if (actionable.length === 0 && referenceOnly.length > 0) {
    return (
      <section class="suggestions" aria-label="Suggestions">
        <ul class="suggestion-notes suggestion-notes-solo">
          {referenceOnly.map((suggestion) => (
            <li key={suggestion.kind} class="suggestion-note">
              {suggestion.heldCount > 0
                ? formatHeld(suggestion)
                : suggestion.reason}
            </li>
          ))}
        </ul>
      </section>
    );
  }

  const ctaLabel =
    totalCount > 0
      ? `Review ${totalCount.toLocaleString()} ${totalCount === 1 ? "conversation" : "conversations"}`
      : "View details";

  return (
    <section class="suggestions" aria-label="Suggestions">
      <div class={`suggestion-banner${expanded ? " expanded" : ""}`}>
        <div class="suggestion-banner-bar">
          <div class="suggestion-banner-copy">
            <Lightbulb
              size={15}
              class="suggestion-banner-icon"
              aria-hidden="true"
            />
            <p class="suggestion-headline">
              <strong>
                {bannerHeadline(actionable, totalCount, totalBytes)}
              </strong>
              {shareText && <span class="suggestion-share"> — {shareText}</span>}
            </p>
          </div>
          <button
            type="button"
            class="pill-btn suggestion-cta"
            disabled={directScope !== null && busy !== null}
            title={directScope !== null ? (busy ?? undefined) : undefined}
            aria-expanded={
              onOpenReview || directScope ? undefined : expanded
            }
            aria-controls={
              onOpenReview || directScope ? undefined : "suggestions-details"
            }
            onClick={() => {
              if (onOpenReview) onOpenReview(result);
              else if (directScope) openScope(directScope);
              else setExpanded((prev) => !prev);
            }}
          >
            <span>{ctaLabel}</span>
            {!onOpenReview && !directScope && (
              <ChevronDown
                size={13}
                class={`section-chevron${expanded ? "" : " collapsed"}`}
                aria-hidden="true"
              />
            )}
          </button>
        </div>

        {expanded && !directScope && (
          <div id="suggestions-details" class="suggestion-details">
            <ul class="suggestion-list">
              {actionable.map((suggestion) => (
                <li key={suggestion.kind} class="suggestion">
                  <p class="suggestion-reason">
                    <strong>{suggestion.reason}</strong>
                    {actionable.length > 1 && suggestion.count > 0 && (
                      <span class="suggestion-summary">
                        {suggestion.count.toLocaleString()}{" "}
                        {suggestion.count === 1
                          ? "conversation"
                          : "conversations"}{" "}
                        · {formatSize(suggestion.bytes)}
                      </span>
                    )}
                  </p>
                  {suggestion.reviewable.length > 0 && (
                    <ul class="suggestion-scopes">
                      {suggestion.reviewable.map((scope) => {
                        const name = groupName(scope.project);
                        const label = `${providerNames[scope.provider]} · ${name}`;
                        return (
                          <li key={`${scope.provider}:${scope.project ?? ""}`}>
                            <ProviderIcon provider={scope.provider} />
                            <span class="suggestion-name" title={label}>
                              <span class="suggestion-project">{name}</span>
                              <span class="suggestion-provider">
                                {" "}
                                · {providerNames[scope.provider]}
                              </span>
                            </span>
                            <span class="suggestion-scope-count num">
                              {scope.conversationIds.length.toLocaleString()}
                            </span>
                            <span class="suggestion-scope-size num">
                              {formatSize(scope.bytes)}
                            </span>
                            <button
                              type="button"
                              class="pill-btn"
                              disabled={busy !== null}
                              title={busy ?? undefined}
                              aria-label={`Review ${scope.conversationIds.length} from ${label}`}
                              onClick={() => openScope(scope)}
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
                        {suggestion.projects.map(([p, project]) => (
                          <li key={`${p}:${project ?? ""}`}>
                            <ProviderIcon provider={p} />
                            <button
                              type="button"
                              class="link-btn"
                              onClick={() => onOpenProject(p, project)}
                            >
                              {providerNames[p]} · {groupName(project)}
                            </button>
                          </li>
                        ))}
                      </ul>
                    )}
                  {suggestion.heldCount > 0 && suggestion.kind !== "growing" && (
                    <p class="suggestion-held">{formatHeld(suggestion)}</p>
                  )}
                </li>
              ))}
            </ul>
            {referenceOnly.length > 0 && (
              <ul class="suggestion-notes">
                {referenceOnly.map((suggestion) => (
                  <li key={suggestion.kind} class="suggestion-note">
                    {suggestion.heldCount > 0
                      ? formatHeld(suggestion)
                      : suggestion.reason}
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </div>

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

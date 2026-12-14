import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { ChevronRight, Trash2 } from "lucide-preact";
import {
  formatDate,
  formatSize,
  groupName,
  listEntries,
  providerNames,
  shortPath,
} from "../../inventory";
import type {
  CleanupReport,
  CleanupSelection,
  Entry,
  Group,
  Provider,
  Recommendations,
  Sort,
  Suggestion,
  SuggestionKind,
  SuggestionScope,
} from "../../inventory";
import { CopyButton } from "../../components/CopyButton";
import { ProviderIcon } from "../../components/ProviderIcon";
import { CleanupDialog } from "../cleanup/CleanupDialog";
import { SortMark } from "./ProjectTable";
import { formatHeld } from "./Suggestions";

const entryKey = (entry: Entry) =>
  `${entry.provider}:${entry.conversationId}`;

const scopeKey = (provider: Provider, project: string | null) =>
  `${provider}:${project ?? ""}`;

export function suggestionTitle(suggestion: Suggestion): string {
  if (suggestion.kind === "largest") {
    return `${suggestion.count.toLocaleString()} largest ${
      suggestion.count === 1 ? "conversation" : "conversations"
    }`;
  }
  return suggestion.reason.replace(/\.$/, "");
}

export function activeSuggestionSummary(
  recommendations: Recommendations,
  initialProvider: Provider | "all" = "all",
  kind?: SuggestionKind,
) {
  const actionable = recommendations.suggestions.filter(
    (s) =>
      s.reviewable.length > 0 ||
      (s.kind === "growing" && s.projects.length > 0),
  );
  const active =
    (kind ? actionable.find((s) => s.kind === kind) : undefined) ??
    actionable[0] ??
    null;
  const scopes = !active
    ? []
    : initialProvider === "all"
      ? active.reviewable
      : active.reviewable.filter((s) => s.provider === initialProvider);
  const bytes = scopes
    .reduce((sum, scope) => sum + BigInt(scope.bytes), 0n)
    .toString();
  const count = scopes.reduce(
    (sum, scope) => sum + scope.conversationIds.length,
    0,
  );
  return { actionable, active, scopes, count, bytes };
}

async function loadScopeEntries(
  scanId: number,
  scope: SuggestionScope,
  fetchPage: typeof listEntries,
): Promise<Entry[]> {
  const wanted = new Set(scope.conversationIds);
  const found: Entry[] = [];
  const stub: Group = {
    provider: scope.provider,
    project: scope.project,
    bytes: scope.bytes,
    count: scope.conversationIds.length,
    modifiedAt: null,
  };
  let offset: number | null = 0;
  while (offset !== null && found.length < wanted.size) {
    const page = await fetchPage(scanId, stub, "size", offset);
    for (const entry of page.entries) {
      if (wanted.has(entry.conversationId)) {
        found.push(entry);
      }
    }
    offset = page.nextOffset;
  }
  return found;
}

/** Full-page review list for a suggestion: filter by project pill, inspect paths,
 * select conversations, and confirm deletion scope by scope. */
export function SuggestionDetail({
  recommendations,
  initialProvider = "all",
  busy,
  heading,
  hideHeader = false,
  loadPage = listEntries,
  onOpenProject,
  onCleaned,
}: {
  recommendations: Recommendations;
  initialProvider?: Provider | "all";
  busy: string | null;
  heading: { current: HTMLHeadingElement | null };
  /** True when the parent toolbar already shows the breadcrumb and title. */
  hideHeader?: boolean;
  loadPage?: typeof listEntries;
  onOpenProject: (provider: Provider, project: string | null) => void;
  onCleaned: (report: CleanupReport) => void;
}) {
  const [kind, setKind] = useState<SuggestionKind>(
    () => activeSuggestionSummary(recommendations, initialProvider).active?.kind ?? "largest",
  );
  const { actionable, active, scopes, count: activeCount, bytes: activeBytes } =
    useMemo(
      () => activeSuggestionSummary(recommendations, initialProvider, kind),
      [recommendations, initialProvider, kind],
    );

  const [scopeFilter, setScopeFilter] = useState<string>("all");
  const [sort, setSort] = useState<Sort>("size");
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [error, setError] = useState("");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
  const [cleanupQueue, setCleanupQueue] = useState<{
    items: CleanupSelection[];
    total: number;
    lastReport: CleanupReport | null;
  } | null>(null);

  useEffect(() => {
    setScopeFilter("all");
    setSelected(new Set());
  }, [recommendations.scanId, kind, initialProvider]);

  useEffect(() => {
    let live = true;
    setEntries(null);
    setError("");
    if (!scopes.length) {
      setEntries([]);
      return;
    }
    void Promise.all(
      scopes.map((scope) =>
        loadScopeEntries(recommendations.scanId, scope, loadPage),
      ),
    )
      .then((groups) => {
        if (!live) return;
        const deduped = new Map<string, Entry>();
        for (const list of groups) {
          for (const entry of list) {
            const key = entryKey(entry);
            if (!deduped.has(key)) deduped.set(key, entry);
          }
        }
        setEntries([...deduped.values()]);
      })
      .catch((failure) => {
        if (live) setError(String(failure));
      });
    return () => {
      live = false;
    };
  }, [recommendations.scanId, scopes, loadPage]);

  function copyPath(path: string) {
    if (!navigator.clipboard) return;
    void navigator.clipboard.writeText(path).then(() => {
      setCopiedPath(path);
      setTimeout(() => {
        setCopiedPath((prev) => (prev === path ? null : prev));
      }, 1500);
    });
  }

  const visibleEntries = useMemo(() => {
    if (!entries) return [];
    const filtered =
      scopeFilter === "all"
        ? entries
        : entries.filter(
            (entry) => scopeKey(entry.provider, entry.project) === scopeFilter,
          );
    return [...filtered].sort((a, b) => {
      if (sort === "modified") {
        return (b.modifiedAt ?? -1) - (a.modifiedAt ?? -1);
      }
      const diff = BigInt(b.bytes) - BigInt(a.bytes);
      return diff > 0n ? 1 : diff < 0n ? -1 : 0;
    });
  }, [entries, scopeFilter, sort]);

  const selectedEntries = useMemo(
    () => (entries ?? []).filter((entry) => selected.has(entryKey(entry))),
    [entries, selected],
  );

  const selectedBytes = useMemo(
    () =>
      selectedEntries.reduce((sum, entry) => sum + BigInt(entry.bytes), 0n),
    [selectedEntries],
  );

  const duplicateNames = useMemo(() => {
    const counts = new Map<string, number>();
    for (const scope of scopes) {
      const name = groupName(scope.project);
      counts.set(name, (counts.get(name) ?? 0) + 1);
    }
    return counts;
  }, [scopes]);

  function startReview() {
    if (selectedEntries.length === 0) return;
    const byScope = new Map<
      string,
      { provider: Provider; project: string | null; ids: string[]; bytes: bigint }
    >();
    for (const entry of selectedEntries) {
      const key = scopeKey(entry.provider, entry.project);
      const existing = byScope.get(key);
      if (existing) {
        existing.ids.push(entry.conversationId);
        existing.bytes += BigInt(entry.bytes);
      } else {
        byScope.set(key, {
          provider: entry.provider,
          project: entry.project,
          ids: [entry.conversationId],
          bytes: BigInt(entry.bytes),
        });
      }
    }
    const items: CleanupSelection[] = [...byScope.values()]
      .sort((a, b) => (b.bytes > a.bytes ? 1 : b.bytes < a.bytes ? -1 : 0))
      .map((item) => ({
        scanId: recommendations.scanId,
        provider: item.provider,
        project: item.project,
        conversationIds: item.ids,
      }));
    setCleanupQueue({ items, total: items.length, lastReport: null });
  }

  const allVisibleSelected =
    visibleEntries.length > 0 &&
    visibleEntries.every((entry) => selected.has(entryKey(entry)));
  const someVisibleSelected =
    !allVisibleSelected &&
    visibleEntries.some((entry) => selected.has(entryKey(entry)));
  const selectAllRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someVisibleSelected;
    }
  }, [someVisibleSelected]);

  const currentSelection = cleanupQueue?.items[0] ?? null;
  const currentStep = cleanupQueue
    ? cleanupQueue.total - cleanupQueue.items.length + 1
    : 1;

  return (
    <div class="detail-view">
      {(!hideHeader || actionable.length > 1) && (
        <div class="suggestion-detail-head">
          {!hideHeader && (
            <div class="suggestion-detail-title">
              <h1 ref={heading} tabIndex={-1}>
                {active ? suggestionTitle(active) : "Suggestions"}
              </h1>
              {activeCount > 0 && (
                <span class="suggestion-detail-total num">
                  {formatSize(activeBytes)}
                </span>
              )}
            </div>
          )}
          {actionable.length > 1 && (
            <div class="segment" role="tablist" aria-label="Suggestion groups">
              {actionable.map((item) => (
                <button
                  key={item.kind}
                  type="button"
                  role="tab"
                  aria-selected={item.kind === active?.kind}
                  aria-pressed={item.kind === active?.kind}
                  onClick={() => setKind(item.kind)}
                >
                  {suggestionTitle(item)}
                </button>
              ))}
            </div>
          )}
        </div>
      )}

      {scopes.length > 0 && (
        <div class="suggestion-filter-bar">
          <div class="suggestion-pills" role="group" aria-label="Filter by project">
            <button
              type="button"
              class={`suggestion-pill${scopeFilter === "all" ? " active" : ""}`}
              aria-pressed={scopeFilter === "all"}
              onClick={() => setScopeFilter("all")}
            >
              All ({activeCount.toLocaleString()})
            </button>
            {scopes.map((scope) => {
              const key = scopeKey(scope.provider, scope.project);
              const name = groupName(scope.project);
              const disambiguate = (duplicateNames.get(name) ?? 0) > 1;
              return (
                <button
                  key={key}
                  type="button"
                  class={`suggestion-pill${scopeFilter === key ? " active" : ""}`}
                  aria-pressed={scopeFilter === key}
                  onClick={() => setScopeFilter(key)}
                >
                  {disambiguate && (
                    <ProviderIcon provider={scope.provider} size={12} />
                  )}
                  <span>
                    {name} ({scope.conversationIds.length.toLocaleString()})
                  </span>
                </button>
              );
            })}
          </div>
          <button
            type="button"
            class="tb-btn"
            disabled={selectedEntries.length === 0 || busy !== null}
            title={busy ?? undefined}
            onClick={startReview}
          >
            <Trash2 size={13} aria-hidden="true" />
            {selectedEntries.length > 0
              ? `Delete ${selectedEntries.length.toLocaleString()} (${formatSize(selectedBytes)})…`
              : "Delete selected…"}
          </button>
        </div>
      )}

      {active?.kind === "growing" && active.projects.length > 0 && (
        <div class="suggestion-growing-strip">
          <span class="muted-caption">Fastest-growing projects:</span>
          {active.projects.map(([provider, project]) => (
            <button
              key={scopeKey(provider, project)}
              type="button"
              class="link-btn"
              onClick={() => onOpenProject(provider, project)}
            >
              <ProviderIcon provider={provider} size={12} />
              <span>
                {providerNames[provider]} · {groupName(project)}
              </span>
            </button>
          ))}
        </div>
      )}

      {error && (
        <p role="alert" class="inline-alert warning">
          {error}
        </p>
      )}
      {!entries && !error && (
        <p role="status" class="empty-list">
          Loading conversations…
        </p>
      )}
      {entries && scopes.length > 0 && (
        <>
          <div class="entries-header suggestion-entries-header">
            <span class="entry-head-first">
              <input
                ref={selectAllRef}
                type="checkbox"
                class="entry-check"
                aria-label="Select all visible conversations"
                checked={allVisibleSelected}
                onChange={(event) => {
                  const on = event.currentTarget.checked;
                  setSelected((old) => {
                    const next = new Set(old);
                    for (const entry of visibleEntries) {
                      const key = entryKey(entry);
                      on ? next.add(key) : next.delete(key);
                    }
                    return next;
                  });
                }}
              />
              <span aria-hidden="true">Conversation</span>
            </span>
            <span aria-hidden="true">Project</span>
            <span aria-hidden="true">Provider</span>
            <button
              type="button"
              class="col-sort-btn"
              onClick={() => setSort("modified")}
            >
              <span>Last active</span>
              <SortMark active={sort === "modified"} />
            </button>
            <button
              type="button"
              class="col-sort-btn col-num"
              onClick={() => setSort("size")}
            >
              <span>Size</span>
              <SortMark active={sort === "size"} />
            </button>
          </div>
          {visibleEntries.length === 0 ? (
            <p class="empty-list">No matching conversations in this snapshot.</p>
          ) : (
            <ul class="entries">
              {visibleEntries.map((entry) => {
                const key = entryKey(entry);
                const checked = selected.has(key);
                return (
                  <li key={key}>
                    <details class="entry-details">
                      <summary class="entry-row suggestion-entry-row">
                        <span class="entry-id-cell">
                          <input
                            type="checkbox"
                            class="entry-check"
                            aria-label={`Select conversation ${entry.conversationId}`}
                            checked={checked}
                            onClick={(event) => event.stopPropagation()}
                            onChange={(event) => {
                              const on = event.currentTarget.checked;
                              setSelected((old) => {
                                const next = new Set(old);
                                on ? next.add(key) : next.delete(key);
                                return next;
                              });
                            }}
                          />
                          <ChevronRight
                            size={14}
                            class="entry-chevron"
                            aria-hidden="true"
                          />
                          <code
                            class="entry-id"
                            title={entry.conversationId}
                          >
                            {entry.conversationId.slice(0, 8)}
                          </code>
                          {entry.archived && (
                            <span class="entry-tag">Archived</span>
                          )}
                          {entry.mapping === "compressed" && (
                            <span class="entry-tag">Compressed</span>
                          )}
                        </span>
                        <span class="suggestion-cell-project">
                          {groupName(entry.project)}
                        </span>
                        <span class="suggestion-cell-provider">
                          <ProviderIcon provider={entry.provider} size={13} />
                          <span>{providerNames[entry.provider]}</span>
                        </span>
                        <span class="entry-date num">
                          {formatDate(entry.modifiedAt)}
                        </span>
                        <strong class="entry-size num">
                          {formatSize(entry.bytes)}
                        </strong>
                      </summary>
                      <div class="entry-paths">
                        <dl class="entry-kv">
                          <dt>ID</dt>
                          <dd>
                            <code class="entry-kv-code">
                              {entry.conversationId}
                            </code>
                            <CopyButton
                              value={entry.conversationId}
                              copied={copiedPath === entry.conversationId}
                              label="Copy conversation ID"
                              onCopy={copyPath}
                            />
                          </dd>
                          {entry.paths.map((path, index) => (
                            <div class="entry-path-row" key={path}>
                              <dt>{index === 0 ? "Location" : ""}</dt>
                              <dd title={path}>
                                <span class="entry-kv-path">
                                  <bdi>{shortPath(path)}</bdi>
                                </span>
                                <CopyButton
                                  value={path}
                                  copied={copiedPath === path}
                                  label="Copy path"
                                  onCopy={copyPath}
                                />
                              </dd>
                            </div>
                          ))}
                        </dl>
                      </div>
                    </details>
                  </li>
                );
              })}
            </ul>
          )}
        </>
      )}

      {active && active.heldCount > 0 && active.kind !== "growing" && (
        <p class="suggestion-detail-note">{formatHeld(active)}</p>
      )}

      {currentSelection && cleanupQueue && (
        <CleanupDialog
          key={`${currentSelection.provider}:${currentSelection.project ?? ""}`}
          selection={currentSelection}
          label={
            cleanupQueue.total > 1
              ? `${groupName(currentSelection.project)} (${currentStep} of ${cleanupQueue.total})`
              : groupName(currentSelection.project)
          }
          onClose={() => {
            const report = cleanupQueue.lastReport;
            setCleanupQueue(null);
            if (report) onCleaned(report);
          }}
          onDone={(report) => {
            const cleanedIds = new Set(currentSelection.conversationIds ?? []);
            setSelected((old) => {
              const next = new Set(old);
              for (const id of cleanedIds) {
                next.delete(`${currentSelection.provider}:${id}`);
              }
              return next;
            });
            const rest = cleanupQueue.items.slice(1);
            if (rest.length > 0) {
              setCleanupQueue({
                items: rest,
                total: cleanupQueue.total,
                lastReport: report,
              });
            } else {
              setCleanupQueue(null);
              onCleaned(report);
            }
          }}
        />
      )}
    </div>
  );
}

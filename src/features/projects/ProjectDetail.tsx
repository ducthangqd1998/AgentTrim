import { useEffect, useState } from "preact/hooks";
import { ChevronRight, Pin, PinOff, Trash2 } from "lucide-preact";
import {
  desktop,
  formatDate,
  formatSize,
  shortPath,
  listEntries,
  providerNames,
  samplePage,
  canClean as canCleanProvider,
} from "../../inventory";
import type {
  CleanupReport,
  CleanupSelection,
  Group,
  Page,
  Policy,
  ProjectRule,
  Snapshot,
  Sort,
} from "../../inventory";
import { CopyButton } from "../../components/CopyButton";
import { Dropdown } from "../../components/Dropdown";
import { ProviderIcon } from "../../components/ProviderIcon";
import { sortOptions, percent } from "../../components/shared";
import { CleanupDialog } from "../cleanup/CleanupDialog";
import { SortMark } from "./ProjectTable";
import {
  isActive,
  ruleValue,
  parseRuleValue,
  projectOptionsWithPolicy,
} from "../settings/ruleOptions";

export function ProjectDetail({
  group,
  label,
  report,
  demo,
  heading,
  busy,
  onCleaned,
  rule,
  inheritedPolicy,
  onRuleChange,
  onReviewRule,
  pinned = new Set<string>(),
  onPin,
}: {
  group: Group;
  label: string;
  report: Snapshot;
  demo: boolean;
  heading: { current: HTMLHeadingElement | null };
  /** Why cleanup waits, such as a running scan; null when it can start. */
  busy: string | null;
  onCleaned: (report: CleanupReport) => void;
  /** The project's own cleanup rule; null when its provider's rule applies. */
  rule: ProjectRule | null;
  /** The provider's policy, shown on "Follow rules" so the inherited limit is visible. */
  inheritedPolicy: Policy;
  /** Absent when the project cannot have a rule: no path, or no desktop app. */
  onRuleChange?: (rule: ProjectRule | null) => Promise<void>;
  /** Opens the provider's rule review dialog so the user can apply the rule now. */
  onReviewRule?: () => void;
  /** Conversation IDs pinned in this provider's current source. */
  pinned?: Set<string>;
  /** Pins or unpins a conversation; absent when pins cannot be saved. */
  onPin?: (conversationId: string, pinned: boolean) => Promise<void>;
}) {
  const [sort, setSort] = useState<Sort>("size");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [cleanup, setCleanup] = useState<CleanupSelection | null>(null);
  const readOnly = !canCleanProvider(group.provider);
  const canClean = desktop && !demo && !readOnly;
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<Page | null>(null);
  const [error, setError] = useState("");
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
  /** Conversations whose pin is being saved. */
  const [pinning, setPinning] = useState<Set<string>>(new Set());
  const [pinnedOnly, setPinnedOnly] = useState(false);

  async function togglePin(id: string, next: boolean) {
    if (!onPin || pinning.has(id)) return;
    setPinning((old) => new Set(old).add(id));
    setError("");
    try {
      await onPin(id, next);
    } catch (failure) {
      // The saved pins are unchanged; only the error is shown.
      setError(String(failure));
    } finally {
      setPinning((old) => {
        const rest = new Set(old);
        rest.delete(id);
        return rest;
      });
    }
  }
  const groupBytes = BigInt(group.bytes);
  // A project rule follows the path, so it also covers this project under other providers.
  const elsewhere = report.groups
    .filter(
      (other) =>
        other.project === group.project && other.provider !== group.provider,
    )
    .map((other) => providerNames[other.provider]);

  function copyPath(path: string) {
    if (!navigator.clipboard) return;
    void navigator.clipboard.writeText(path).then(() => {
      setCopiedPath(path);
      setTimeout(() => {
        setCopiedPath((prev) => (prev === path ? null : prev));
      }, 1500);
    });
  }
  useEffect(() => {
    let live = true;
    setPage(null);
    setError("");
    const result = demo
      ? Promise.resolve(samplePage(group))
      : listEntries(report.scanId, group, sort, offset);
    void result
      .then((next) => {
        if (live) setPage(next);
      })
      .catch((failure) => {
        if (live) setError(String(failure));
      });
    return () => {
      live = false;
    };
  }, [demo, group, report.scanId, sort, offset]);

  return (
    <div class="detail-view">
      <div class="detail-head">
        <div class="detail-identity">
          <h1 ref={heading} tabIndex={-1}>
            <span title={providerNames[group.provider]}>
              <ProviderIcon provider={group.provider} size={18} />
            </span>
            <span class="sr-only">{providerNames[group.provider]}: </span>
            {label}
          </h1>
          <div class="detail-sub">
            {group.project ? (
              <span class="detail-path" title={group.project}>
                <bdi>{shortPath(group.project)}</bdi>
              </span>
            ) : (
              <span class="detail-path-empty">Project path unavailable</span>
            )}
            {onRuleChange && rule && elsewhere.length > 0 && (
              <>
                <span aria-hidden="true">·</span>
                <span>
                  Its cleanup rule also covers {elsewhere.join(" and ")}
                </span>
              </>
            )}
          </div>
        </div>
        <div class="detail-total">
          <div class="summary-value">{formatSize(group.bytes)}</div>
          <div class="summary-caption">
            {percent(
              BigInt(report.bytes) === 0n
                ? 0
                : Number((groupBytes * 100_000n) / BigInt(report.bytes)) / 1000,
            )}{" "}
            of scanned storage
          </div>
        </div>
      </div>

      <div class="detail-list-bar">
        <h2>Conversations</h2>
        <div class="detail-list-controls">
          <span class="section-meta">
            {group.count.toLocaleString()}{" "}
            {group.count === 1 ? "conversation" : "conversations"}
          </span>
          {onRuleChange && (
            <span
              class="rule-field"
              title="Cleanup rules for this project, under every provider"
            >
              <span aria-hidden="true">Cleanup</span>
              <Dropdown
                label="Cleanup rules for this project"
                value={ruleValue(rule)}
                options={projectOptionsWithPolicy(inheritedPolicy)}
                align="right"
                onChange={(value) =>
                  void onRuleChange(parseRuleValue(value)).catch((failure) =>
                    setError(String(failure)),
                  )
                }
              />
              {onReviewRule &&
                (rule?.kind === "maxAge" ||
                  (rule === null && isActive(inheritedPolicy))) && (
                  <button
                    type="button"
                    class="tb-btn"
                    disabled={busy !== null}
                    title={busy ?? "Review and apply cleanup rules"}
                    onClick={onReviewRule}
                  >
                    Review…
                  </button>
                )}
            </span>
          )}
          {!readOnly && (onPin || pinned.size > 0) && (
            <label class="pin-filter">
              <input
                type="checkbox"
                checked={pinnedOnly}
                onChange={(event) => setPinnedOnly(event.currentTarget.checked)}
              />
              <span>Pinned only</span>
            </label>
          )}
          <Dropdown
            label="Sort conversations"
            value={sort}
            options={sortOptions}
            align="right"
            onChange={(next) => {
              setOffset(0);
              setSort(next);
            }}
          />
          {canClean && (
            <button
              type="button"
              class="tb-btn"
              disabled={busy !== null}
              title={busy ?? undefined}
              onClick={() =>
                setCleanup({
                  scanId: report.scanId,
                  provider: group.provider,
                  project: group.project,
                  conversationIds: selected.size ? [...selected] : null,
                })
              }
            >
              <Trash2 size={13} aria-hidden="true" />
              {selected.size
                ? `Delete ${selected.size.toLocaleString()}…`
                : "Delete All…"}
            </button>
          )}
        </div>
      </div>
      {cleanup && (
        <CleanupDialog
          selection={cleanup}
          label={label}
          onClose={() => setCleanup(null)}
          onDone={(result) => {
            setCleanup(null);
            setSelected(new Set());
            onCleaned(result);
          }}
        />
      )}

      {readOnly && desktop && !demo && (
        <p class="inline-alert" role="note">
          {providerNames[group.provider]} is read-only: AgentTrim measures it
          and never deletes from it.
        </p>
      )}
      {error && (
        <p role="alert" class="inline-alert warning">
          {error}
        </p>
      )}
      {!page && !error && (
        <p role="status" class="empty-list">
          Loading conversations…
        </p>
      )}
      {page && (
        <>
          <div class="entries-header">
            <span class="entry-head-first">
              {canClean && (
                <input
                  type="checkbox"
                  class="entry-check"
                  aria-label="Select all conversations on this page"
                  checked={
                    page.entries.length > 0 &&
                    page.entries.every((entry) =>
                      selected.has(entry.conversationId),
                    )
                  }
                  onChange={(event) => {
                    const on = event.currentTarget.checked;
                    setSelected((old) => {
                      const next = new Set(old);
                      for (const entry of page.entries)
                        on
                          ? next.add(entry.conversationId)
                          : next.delete(entry.conversationId);
                      return next;
                    });
                  }}
                />
              )}
              <span aria-hidden="true">Conversation</span>
            </span>
            <span class="col-location" aria-hidden="true">
              Location
            </span>
            <span class="col-sort-head" aria-hidden="true">
              Modified <SortMark active={sort === "modified"} />
            </span>
            <span class="col-num col-share" aria-hidden="true">
              Share
            </span>
            <span class="col-num col-size-head" aria-hidden="true">
              Size <SortMark active={sort === "size"} />
            </span>
          </div>
          {pinnedOnly &&
            !page.entries.some((entry) => pinned.has(entry.conversationId)) && (
              <p class="empty-list">No pinned conversations on this page.</p>
            )}
          <ul class="entries">
            {page.entries
              .filter(
                (entry) => !pinnedOnly || pinned.has(entry.conversationId),
              )
              .map((entry) => {
                const isPinned = pinned.has(entry.conversationId);
                const pct =
                  groupBytes === 0n
                    ? 0
                    : Number((BigInt(entry.bytes) * 100_000n) / groupBytes) /
                      1000;
                return (
                  <li key={`${entry.conversationId}:${entry.paths[0]}`}>
                    <details class="entry-details">
                      <summary class="entry-row">
                        <span class="entry-id-cell">
                          {canClean && (
                            <input
                              type="checkbox"
                              class="entry-check"
                              aria-label={`Select conversation ${entry.conversationId}`}
                              checked={selected.has(entry.conversationId)}
                              onClick={(event) => event.stopPropagation()}
                              onChange={(event) => {
                                const on = event.currentTarget.checked;
                                setSelected((old) => {
                                  const next = new Set(old);
                                  on
                                    ? next.add(entry.conversationId)
                                    : next.delete(entry.conversationId);
                                  return next;
                                });
                              }}
                            />
                          )}
                          <ChevronRight
                            size={14}
                            class="entry-chevron"
                            aria-hidden="true"
                          />
                          <code class="entry-id" title={entry.conversationId}>
                            {entry.conversationId.slice(0, 8)}
                          </code>
                          {isPinned && <span class="entry-tag">Pinned</span>}
                          {entry.archived && (
                            <span class="entry-tag">Archived</span>
                          )}
                          {entry.mapping === "compressed" && (
                            <span class="entry-tag">Compressed</span>
                          )}
                        </span>
                        <span
                          class="entry-location-cell"
                          title={entry.paths.join("\n")}
                        >
                          <span class="entry-location">
                            <bdi>{entry.paths[0]}</bdi>
                          </span>
                          {entry.paths.length > 1 && (
                            <span class="entry-more">
                              +{entry.paths.length - 1}
                            </span>
                          )}
                        </span>
                        <span class="entry-date num">
                          {formatDate(entry.modifiedAt)}
                        </span>
                        <span class="entry-share">
                          <span class="mini-track" aria-hidden="true">
                            <span
                              class={`mini-fill provider-bg-${group.provider}`}
                              style={{
                                width: `${Math.max(pct, pct > 0 ? 4 : 0)}%`,
                              }}
                            />
                          </span>
                          <span class="share-pct num">{percent(pct)}</span>
                        </span>
                        <strong class="entry-size num">
                          {formatSize(entry.bytes)}
                        </strong>
                      </summary>
                      {onPin && !readOnly && (
                        <div class="entry-actions">
                          <button
                            type="button"
                            class="pill-btn"
                            aria-pressed={isPinned}
                            disabled={pinning.has(entry.conversationId)}
                            aria-label={`${isPinned ? "Unpin" : "Pin"} conversation ${entry.conversationId}`}
                            onClick={() =>
                              void togglePin(entry.conversationId, !isPinned)
                            }
                          >
                            {isPinned ? (
                              <PinOff size={12} aria-hidden="true" />
                            ) : (
                              <Pin size={12} aria-hidden="true" />
                            )}
                            {pinning.has(entry.conversationId)
                              ? "Saving…"
                              : isPinned
                                ? "Unpin"
                                : "Pin"}
                          </button>
                          <span class="muted-caption">
                            Pinned conversations are never removed by rules.
                          </span>
                        </div>
                      )}
                      <dl class="entry-paths">
                        <div class="entry-path-row">
                          <dt>Conversation ID</dt>
                          <dd>
                            <code>{entry.conversationId}</code>
                            <CopyButton
                              value={entry.conversationId}
                              label="conversation ID"
                              copied={copiedPath === entry.conversationId}
                              onCopy={copyPath}
                            />
                          </dd>
                        </div>
                        {entry.paths.map((path, index) => (
                          <div class="entry-path-row" key={path}>
                            <dt>
                              {index === 0
                                ? entry.paths.length > 1
                                  ? "Storage paths"
                                  : "Storage path"
                                : ""}
                            </dt>
                            <dd>
                              <code>{path}</code>
                              <CopyButton
                                value={path}
                                label={`path ${path}`}
                                copied={copiedPath === path}
                                onCopy={copyPath}
                              />
                            </dd>
                          </div>
                        ))}
                        {entry.mapping !== "recorded" && (
                          <div class="entry-path-row">
                            <dt>Project</dt>
                            <dd class="entry-note">
                              {entry.mapping === "compressed"
                                ? "Not read: the rollout is compressed."
                                : entry.mapping === "providerUnverified"
                                  ? "Not recorded by this provider."
                                  : "Project metadata is unavailable."}
                            </dd>
                          </div>
                        )}
                      </dl>
                    </details>
                  </li>
                );
              })}
          </ul>
          {(offset > 0 || page.nextOffset !== null) && (
            <div class="pagination">
              <button
                class="tb-btn"
                disabled={!offset}
                onClick={() => setOffset(Math.max(0, offset - 100))}
              >
                Previous
              </button>
              <span class="num">
                {offset + 1}–{offset + page.entries.length} of {page.total}
              </span>
              <button
                class="tb-btn"
                disabled={page.nextOffset === null}
                onClick={() => setOffset(page.nextOffset ?? offset)}
              >
                Next
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

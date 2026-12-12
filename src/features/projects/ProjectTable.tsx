import { ArrowDown, FolderOpen, Search } from "lucide-preact";
import { formatSize, shortPath, providerNames } from "../../inventory";
import type { Group, Labeler, Provider, Sort } from "../../inventory";
import { ProviderIcon } from "../../components/ProviderIcon";
import { groupKey, percent } from "../../components/shared";

export function SortMark({ active }: { active: boolean }) {
  return active ? (
    <>
      <ArrowDown size={11} aria-hidden="true" />
      <span class="sr-only">, sorted descending</span>
    </>
  ) : null;
}

export function ProjectTable({
  groups,
  totalBytes,
  label,
  sort,
  open,
  clear,
  filters,
  emptyProvider,
}: {
  groups: Group[];
  totalBytes: bigint;
  label: Labeler;
  sort: Sort;
  open: (group: Group) => void;
  clear?: () => void;
  /** What is narrowing the list, so an empty result says why. */
  filters?: string[];
  /** Set when the chosen provider has no conversations at all, so the list is empty, not filtered. */
  emptyProvider?: Provider;
}) {
  if (!groups.length) {
    const none = !!emptyProvider;
    return (
      <div class="empty-state">
        <div class="empty-art" aria-hidden="true">
          {emptyProvider ? (
            <ProviderIcon provider={emptyProvider} size={36} />
          ) : clear ? (
            <Search size={22} />
          ) : (
            <FolderOpen size={22} />
          )}
        </div>
        <h3>
          {emptyProvider
            ? `${providerNames[emptyProvider]} is empty`
            : clear
              ? "No matching projects"
              : "Nothing to show yet"}
        </h3>
        <p>
          {emptyProvider
            ? "No conversations were found in this source. Rescan to refresh it."
            : clear
              ? "Try a different search, or remove the filters below."
              : "No conversations were found in the scanned storage."}
        </p>
        {!none && clear && filters && filters.length > 0 && (
          <ul class="filter-chips" aria-label="Active filters">
            {filters.map((text) => (
              <li key={text}>{text}</li>
            ))}
          </ul>
        )}
        {clear && (
          <button class="tb-btn" onClick={clear}>
            {none ? "Show all providers" : "Clear filters"}
          </button>
        )}
      </div>
    );
  }

  return (
    <div class="project-table" role="table" aria-label="Projects">
      <div class="table-columns" role="row">
        <span role="columnheader">Project</span>
        <span role="columnheader" class="col-location">
          Location
        </span>
        <span role="columnheader">Provider</span>
        <span role="columnheader" class="col-num">
          Conversations
        </span>
        <span role="columnheader" class="col-num">
          Share
        </span>
        <span role="columnheader" class="col-num col-size-head">
          Size <SortMark active={sort === "size"} />
        </span>
      </div>
      {groups.map((item) => {
        const key = groupKey(item);
        const pct =
          totalBytes === 0n
            ? 0
            : Number((BigInt(item.bytes) * 100_000n) / totalBytes) / 1000;
        return (
          <div class="table-row" role="row" key={key}>
            <span class="project-cell" role="cell">
              <button class="project-link" onClick={() => open(item)}>
                {label(item)}
              </button>
            </span>
            <span
              role="cell"
              class="location-cell"
              title={item.project ?? undefined}
            >
              {item.project ? (
                <bdi>{shortPath(item.project)}</bdi>
              ) : (
                <span class="location-none">Path unavailable</span>
              )}
            </span>
            <span role="cell" class="provider-cell">
              <ProviderIcon provider={item.provider} size={15} />
              <span>{providerNames[item.provider]}</span>
            </span>
            <span role="cell" class="num count-cell">
              {item.count.toLocaleString()}
              <span class="count-unit">
                {" "}
                {item.count === 1 ? "conversation" : "conversations"}
              </span>
            </span>
            <span role="cell" class="share-cell">
              <span class="mini-track" aria-hidden="true">
                <span
                  class={`mini-fill provider-bg-${item.provider}`}
                  style={{ width: `${Math.max(pct, pct > 0 ? 3 : 0)}%` }}
                />
              </span>
              <span class="share-pct num">{percent(pct)}</span>
            </span>
            <span role="cell" class="num size-cell">
              {formatSize(item.bytes)}
            </span>
          </div>
        );
      })}
    </div>
  );
}

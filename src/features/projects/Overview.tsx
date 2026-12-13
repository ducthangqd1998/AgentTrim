import { formatSize, providerNames } from "../../inventory";
import type { Coverage, Provider, Snapshot } from "../../inventory";
import { scannedLabel, percent } from "../../components/shared";

export function Unavailable() {
  return (
    <>
      <span aria-hidden="true">—</span>
      <span class="sr-only">Unavailable</span>
    </>
  );
}

/** Total storage, split by provider in one capacity bar. Its legend is the provider list, and
 * selecting a provider filters the projects below. Per-project detail lives in the table. */
export function AnalyticsStrip({
  report,
  demo,
  providerTotals,
  selected,
  onSelectProvider,
}: {
  report: Snapshot;
  demo: boolean;
  providerTotals: {
    id: Provider;
    source: Coverage | undefined;
    total: bigint;
    conversations: number;
    fraction: number;
  }[];
  selected: Provider | "all";
  onSelectProvider: (provider: Provider | "all") => void;
}) {
  const visible = providerTotals.filter(
    ({ source, total }) => total > 0n && source?.recognized !== false,
  );

  return (
    <section class="storage-summary" aria-label="Storage summary">
      <div class="summary-total">
        <div class="summary-value">{formatSize(report.bytes)}</div>
        <div class="summary-caption">
          {report.count.toLocaleString()}{" "}
          {report.count === 1 ? "conversation" : "conversations"} in{" "}
          {report.groups.length.toLocaleString()}{" "}
          {report.groups.length === 1 ? "project" : "projects"}
          {" · "}
          {demo ? "Synthetic inventory" : scannedLabel(report)}
        </div>
      </div>

      {visible.length > 0 && (
        <div
          class="capacity-bar"
          role="img"
          aria-label={`Storage by provider: ${visible
            .map(
              ({ id, total, fraction }) =>
                `${providerNames[id]} ${formatSize(total)} (${percent(fraction)})`,
            )
            .join(", ")}`}
        >
          {visible.map(({ id, total, fraction }) => (
            <span
              key={id}
              class={`capacity-part provider-bg-${id}${selected !== "all" && selected !== id ? " dimmed" : ""}`}
              style={{ flexGrow: Number(total) / 1048576 }}
              title={`${providerNames[id]} · ${formatSize(total)} · ${percent(fraction)}`}
            />
          ))}
        </div>
      )}

      <ul class="capacity-legend" aria-label="Storage by provider">
        {providerTotals.map(
          ({ id, source, total, conversations, fraction }) => {
            const unavailable = source !== undefined && !source.recognized;
            const active = selected === id;
            return (
              <li key={id}>
                <button
                  type="button"
                  class={`legend-btn${active ? " active" : ""}`}
                  aria-pressed={active}
                  title={
                    active
                      ? "Show all providers"
                      : `Show only ${providerNames[id]} projects`
                  }
                  onClick={() => onSelectProvider(active ? "all" : id)}
                >
                  <span class={`dot ${id}`} aria-hidden="true" />
                  <span class="legend-name">{providerNames[id]}</span>
                  <span class="legend-figures">
                    <strong class="legend-val">
                      {unavailable ? <Unavailable /> : formatSize(total)}
                    </strong>
                    <span class="legend-meta">
                      {unavailable
                        ? "Layout not recognized"
                        : `${conversations.toLocaleString()} ${conversations === 1 ? "conversation" : "conversations"} · ${percent(fraction)}`}
                    </span>
                  </span>
                </button>
              </li>
            );
          },
        )}
      </ul>
    </section>
  );
}

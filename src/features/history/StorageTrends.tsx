import { useEffect, useRef, useState } from "preact/hooks";
import { ChevronRight, CircleAlert } from "lucide-preact";
import {
  formatChange,
  formatSize,
  getStorageHistory,
  groupName,
  providerNames,
  providers,
  sampleTrends,
  toIpcError,
} from "../../inventory";
import type {
  Growth,
  Provider,
  StorageTrends as Trends,
} from "../../inventory";
import { Dropdown, type SelectOption } from "../../components/Dropdown";
import { ProviderIcon } from "../../components/ProviderIcon";

type Load =
  | { kind: "loading" }
  | { kind: "ready"; trends: Trends }
  | { kind: "failed"; message: string };

const dayLabel = new Intl.DateTimeFormat("en", {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});
const shortDay = (day: string) => dayLabel.format(new Date(`${day}T00:00:00Z`));

/** Daily totals for the last 7 or 30 UTC days, from AgentTrim's own history of scans. */
export function StorageTrends({
  demo,
  load,
  inSnapshot,
  onOpenProject,
}: {
  demo: boolean;
  load?: (days: 7 | 30, provider: Provider | null) => Promise<Trends>;
  /** Whether the current snapshot still has this provider's project. */
  inSnapshot: (provider: Provider, project: string | null) => boolean;
  onOpenProject: (provider: Provider, project: string | null) => void;
}) {
  const [days, setDays] = useState<7 | 30>(7);
  const [provider, setProvider] = useState<Provider | null>(null);
  const [state, setState] = useState<Load>({ kind: "loading" });
  // Only the latest request may update the view.
  const request = useRef(0);
  const fallback = demo
    ? async (d: 7 | 30, p: Provider | null) => sampleTrends(d, p)
    : getStorageHistory;
  const loader = useRef(load ?? fallback);
  loader.current = load ?? fallback;

  useEffect(() => {
    const id = ++request.current;
    setState({ kind: "loading" });
    loader.current(days, provider).then(
      (trends) => {
        if (id === request.current) setState({ kind: "ready", trends });
      },
      (failure: unknown) => {
        if (id === request.current)
          setState({ kind: "failed", message: toIpcError(failure).message });
      },
    );
  }, [days, provider, demo]);

  const providerOptions: SelectOption<Provider | "all">[] = [
    { value: "all", label: "All providers" },
    ...providers.map((id) => ({
      value: id,
      label: providerNames[id],
      provider: id,
    })),
  ];

  return (
    <section
      class="settings-block history-block"
      aria-labelledby="trends-title"
    >
      <div class="history-head">
        <h2 id="trends-title">Storage trends</h2>
        <div class="history-controls">
          <div class="segment" role="group" aria-label="Period">
            {([7, 30] as const).map((value) => (
              <button
                key={value}
                aria-pressed={days === value}
                onClick={() => setDays(value)}
              >
                {value} days
              </button>
            ))}
          </div>
          <Dropdown
            label="Provider"
            value={provider ?? "all"}
            options={providerOptions}
            align="right"
            onChange={(value) => setProvider(value === "all" ? null : value)}
          />
        </div>
      </div>
      <div class="settings-card history-card" aria-live="polite">
        {state.kind === "loading" ? (
          <p class="muted-caption">Loading history…</p>
        ) : state.kind === "failed" ? (
          <div class="inline-alert warning" role="status">
            <CircleAlert size={14} aria-hidden="true" />
            <span>{state.message} Scans and cleanups still work.</span>
          </div>
        ) : (
          <TrendsBody
            trends={state.trends}
            days={days}
            inSnapshot={inSnapshot}
            onOpenProject={onOpenProject}
          />
        )}
      </div>
    </section>
  );
}

function TrendsBody({
  trends,
  days,
  inSnapshot,
  onOpenProject,
}: {
  trends: Trends;
  days: number;
  inSnapshot: (provider: Provider, project: string | null) => boolean;
  onOpenProject: (provider: Provider, project: string | null) => void;
}) {
  const recorded = trends.days.filter((day) => day.bytes !== null);
  if (!recorded.length)
    return (
      <p class="muted-caption">
        No history yet. Each completed scan adds a point for its day, so trends
        appear after scans on two different days.
      </p>
    );
  const max = recorded.reduce(
    (top, day) =>
      BigInt(day.bytes as string) > top ? BigInt(day.bytes as string) : top,
    1n,
  );
  const latest = recorded[recorded.length - 1];
  const missing = trends.days.length - recorded.length;
  const manyDays = trends.days.length > 10;
  const midIndex = Math.floor((trends.days.length - 1) / 2);
  return (
    <>
      <div class="history-summary">
        <div class="history-change">
          {trends.change ? (
            <>
              <strong>{formatChange(trends.change.bytes)}</strong>
              <span class="muted-caption">
                from {shortDay(trends.change.from)} to{" "}
                {shortDay(trends.change.to)}
              </span>
            </>
          ) : (
            <>
              <strong class="num">
                {formatSize(latest.bytes as string)}
              </strong>
              <span class="muted-caption">
                Not enough complete scans in the last {days} days to compare.
              </span>
            </>
          )}
        </div>
        <span class="history-coverage num">
          {recorded.length} of {trends.days.length} days
        </span>
      </div>
      <div
        class={`history-chart-frame${manyDays ? " dense" : ""}`}
        role="img"
        aria-label={`Daily storage, ${recorded.length} of ${trends.days.length} days recorded. The table below has every value.`}
      >
        <div class="history-yaxis" aria-hidden="true">
          <span>{formatSize(max.toString())}</span>
          <span>0</span>
        </div>
        <div class="history-chart">
          {trends.days.map((day, index) => {
            const showAxis =
              !manyDays ||
              index === 0 ||
              index === midIndex ||
              index === trends.days.length - 1;
            const heightPct =
              day.bytes === null
                ? 0
                : Math.max(4, Number((BigInt(day.bytes) * 100n) / max));
            return (
              <div
                key={day.day}
                class="history-col"
                title={`${shortDay(day.day)}: ${day.bytes === null ? "no scan" : formatSize(day.bytes)}`}
              >
                <div class="history-bar-slot">
                  <span
                    class={`history-bar${day.bytes === null ? " missing" : ""}${day.complete ? "" : " partial"}`}
                    style={
                      day.bytes === null
                        ? undefined
                        : { height: `${heightPct}%` }
                    }
                  />
                </div>
                <span
                  class={`history-axis-label${showAxis ? "" : " hidden-tick"}`}
                  aria-hidden="true"
                >
                  {showAxis ? shortDay(day.day) : ""}
                </span>
              </div>
            );
          })}
        </div>
      </div>
      <div class="history-meta-row">
        <details class="history-table">
          <summary>
            <ChevronRight
              size={13}
              class="entry-chevron"
              aria-hidden="true"
            />
            <span>Daily values</span>
          </summary>
          <table>
            <thead>
              <tr>
                <th scope="col">Day (UTC)</th>
                <th scope="col" class="col-num">
                  Storage
                </th>
              </tr>
            </thead>
            <tbody>
              {trends.days.map((day) => (
                <tr key={day.day}>
                  <th scope="row">{shortDay(day.day)}</th>
                  <td class="col-num">
                    {day.bytes === null
                      ? "No scan"
                      : `${formatSize(day.bytes)}${day.complete ? "" : " (incomplete scan)"}`}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </details>
        {missing > 0 && (
          <p class="history-missing-note muted-caption">
            {missing} {missing === 1 ? "day has" : "days have"} no scan and{" "}
            {missing === 1 ? "is" : "are"} left out, not counted as zero.
          </p>
        )}
      </div>
      {trends.providers.length > 0 && (
        <GrowthList title="By provider" rows={trends.providers} />
      )}
      {trends.projects.length > 0 && (
        <GrowthList
          title="Fastest-growing projects"
          rows={trends.projects}
          inSnapshot={inSnapshot}
          onOpenProject={onOpenProject}
        />
      )}
    </>
  );
}

function GrowthList({
  title,
  rows,
  inSnapshot,
  onOpenProject,
}: {
  title: string;
  rows: Growth[];
  inSnapshot?: (provider: Provider, project: string | null) => boolean;
  onOpenProject?: (provider: Provider, project: string | null) => void;
}) {
  return (
    <div class="history-growth">
      <h3>{title}</h3>
      <ul>
        {rows.map((row) => {
          const isProject = row.key !== null;
          const name = !isProject
            ? providerNames[row.provider]
            : row.unassigned
              ? groupName(null)
              : row.project
                ? groupName(row.project)
                : "A project no longer in the scan";
          const project = row.unassigned ? null : row.project;
          const openable =
            isProject &&
            onOpenProject &&
            (row.unassigned || row.project !== null) &&
            inSnapshot?.(row.provider, project);
          return (
            <li key={`${row.provider}:${row.key ?? "*"}`}>
              <ProviderIcon provider={row.provider} />
              {openable ? (
                <button
                  type="button"
                  class="link-btn"
                  onClick={() => onOpenProject(row.provider, project)}
                >
                  {name}
                </button>
              ) : (
                <span>{name}</span>
              )}
              {isProject && (
                <span class="muted-caption">{providerNames[row.provider]}</span>
              )}
              <strong class="history-delta">{formatChange(row.bytes)}</strong>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

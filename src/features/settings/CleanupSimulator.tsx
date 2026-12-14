import { useEffect, useId, useRef, useState } from "preact/hooks";
import { CircleAlert } from "lucide-preact";
import {
  KEEP_NEWEST,
  formatSize,
  providerNames,
  simulateRetention,
  toIpcError,
} from "../../inventory";
import type { Policy, Provider, Simulation, Stay } from "../../inventory";
import { Dropdown, type SelectOption } from "../../components/Dropdown";

const stayNames: Record<Stay, string> = {
  pinned: "pinned",
  keptProject: "in a kept project",
  newest: "among the newest of their project",
  recent: "changed in the last 24 hours",
  noDate: "without a modification date",
  excluded: "holding an excluded path",
  withinLimits: "within the limits",
};

type Draft = { days: string; mib: string; keep: string };

const draftOf = (policy: Policy): Draft => ({
  days: policy.maxAgeDays?.toString() ?? "",
  mib: policy.maxMib?.toString() ?? "",
  keep: String(KEEP_NEWEST),
});

/** A whole number in range, null for empty, or undefined when invalid. */
function parse(text: string, min: number, max: number) {
  if (text.trim() === "") return null;
  const value = Number(text);
  return Number.isInteger(value) && value >= min && value <= max
    ? value
    : undefined;
}

/** Tries a draft rule on the current scan. Trying saves nothing; Save stores the age and size
 * limits as the provider's rule; Review opens the usual reviewed plan for the saved rule. */
export function CleanupSimulator({
  providers,
  scanId,
  policyOf,
  scheduled,
  simulate = simulateRetention,
  onSave,
  onReview,
}: {
  providers: Provider[];
  /** The current real scan, or null when there is none to try against. */
  scanId: number | null;
  policyOf: (provider: Provider) => Policy;
  /** Rules also run on a schedule, so saving changes what those runs delete. */
  scheduled: boolean;
  simulate?: typeof simulateRetention;
  onSave: (provider: Provider, policy: Policy) => Promise<void>;
  onReview: (provider: Provider) => void;
}) {
  const [provider, setProvider] = useState<Provider>(providers[0]);
  const [draft, setDraft] = useState<Draft>(() =>
    draftOf(policyOf(providers[0])),
  );
  const [result, setResult] = useState<Simulation | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  // Only the answer to the latest draft is shown.
  const request = useRef(0);

  const days = parse(draft.days, 1, 3650);
  const mib = parse(draft.mib, 1, 1_000_000_000);
  const keep = parse(draft.keep, 0, 100);
  const valid =
    days !== undefined &&
    mib !== undefined &&
    keep !== undefined &&
    keep !== null;
  const policy: Policy = { maxAgeDays: days ?? null, maxMib: mib ?? null };
  const current = policyOf(provider);
  const changed =
    valid &&
    (policy.maxAgeDays !== current.maxAgeDays ||
      policy.maxMib !== current.maxMib);

  useEffect(() => {
    const id = ++request.current;
    setError("");
    if (scanId === null || !valid) {
      setResult(null);
      return;
    }
    const timer = setTimeout(() => {
      simulate(scanId, provider, policy, keep).then(
        (next) => id === request.current && setResult(next),
        (failure: unknown) => {
          if (id !== request.current) return;
          setResult(null);
          setError(toIpcError(failure).message);
        },
      );
    }, 250);
    return () => clearTimeout(timer);
  }, [scanId, provider, draft.days, draft.mib, draft.keep]);

  function choose(next: Provider) {
    setProvider(next);
    setDraft(draftOf(policyOf(next)));
    setSaved(false);
  }

  async function save() {
    if (!changed) return;
    setSaving(true);
    setError("");
    try {
      await onSave(provider, policy);
      setSaved(true);
    } catch (failure) {
      setError(toIpcError(failure).message);
    } finally {
      setSaving(false);
    }
  }

  const fieldId = useId();
  const providerOptions: SelectOption<Provider>[] = providers.map((id) => ({
    value: id,
    label: providerNames[id],
    provider: id,
  }));

  const field = (
    key: keyof Draft,
    label: string,
    unit: string,
    hint: string,
    invalid: boolean,
  ) => {
    const id = `${fieldId}-${key}`;
    return (
      <div class="simulator-field">
        <label class="simulator-label" for={id}>
          {label}
        </label>
        <div class="simulator-input-box">
          <input
            id={id}
            type="number"
            inputMode="numeric"
            min={key === "keep" ? 0 : 1}
            value={draft[key]}
            placeholder={hint}
            aria-invalid={invalid}
            onInput={(event) => {
              setSaved(false);
              setDraft({ ...draft, [key]: event.currentTarget.value });
            }}
          />
          <span class="simulator-unit" aria-hidden="true">
            {unit}
          </span>
        </div>
      </div>
    );
  };

  return (
    <section class="settings-block" aria-labelledby="simulator-title">
      <h2 id="simulator-title">Try a rule</h2>
      <div class="settings-card simulator">
        <div class="setting-row">
          <div class="setting-copy">
            <strong>Provider</strong>
            <p>Preview how limits affect a source before saving.</p>
          </div>
          <Dropdown
            label="Provider"
            value={provider}
            options={providerOptions}
            align="right"
            onChange={choose}
          />
        </div>

        <div class="simulator-inputs">
          {field("days", "Older than (days)", "days", "Off", days === undefined)}
          {field("mib", "Size limit (MiB)", "MiB", "Off", mib === undefined)}
          {field(
            "keep",
            "Keep newest per project",
            "kept",
            String(KEEP_NEWEST),
            !(keep !== undefined && keep !== null),
          )}
        </div>

        <div class="simulator-preview">
          {scanId === null ? (
            <p class="muted-caption">Scan first to try a rule on your data.</p>
          ) : !valid ? (
            <p class="muted-caption" role="status">
              Enter whole numbers: days 1–3650, MiB at least 1, keep 0–100.
            </p>
          ) : error ? (
            <div class="inline-alert warning" role="status">
              <CircleAlert size={14} aria-hidden="true" />
              <span>{error}</span>
            </div>
          ) : result ? (
            <div class="simulator-result" aria-live="polite">
              <div class="simulator-impact">
                <strong class="simulator-sizes num">
                  {formatSize(result.before)} → {formatSize(result.after)}
                </strong>
                <span
                  class={`simulator-removed num${result.selected > 0 ? " active" : ""}`}
                >
                  {result.selected.toLocaleString()}{" "}
                  {result.selected === 1 ? "conversation" : "conversations"} (
                  {formatSize(result.selectedBytes)}) would be removed
                </span>
              </div>
              {Object.keys(result.kept).length > 0 && (
                <p class="muted-caption">
                  Staying:{" "}
                  {Object.entries(result.kept)
                    .map(
                      ([stay, count]) => `${count} ${stayNames[stay as Stay]}`,
                    )
                    .join(", ")}
                  .
                </p>
              )}
              {result.overCap && (
                <p class="muted-caption warning-text">
                  The size limit cannot be reached: the conversations above that
                  stay are still counted.
                </p>
              )}
            </div>
          ) : (
            <p class="muted-caption">Trying…</p>
          )}
          {keep !== KEEP_NEWEST && valid && (
            <p class="muted-caption">
              Keeping {keep} newest is for trying only. Saved rules always keep{" "}
              {KEEP_NEWEST}.
            </p>
          )}
          {scheduled && changed && (
            <p class="muted-caption">
              Rules run on a schedule: saving changes what the next scheduled
              run deletes.
            </p>
          )}
        </div>

        <div class="simulator-actions">
          <button
            type="button"
            class="pill-btn"
            disabled={!changed || saving}
            onClick={() => setDraft(draftOf(current))}
          >
            Reset
          </button>
          {saved && !changed && (
            <span class="muted-caption" role="status">
              Saved.
            </span>
          )}
          <div class="simulator-actions-right">
            <button
              type="button"
              class="pill-btn"
              disabled={!changed || saving}
              onClick={() => void save()}
            >
              {saving ? "Saving…" : "Save as rule"}
            </button>
            <button
              type="button"
              class="pill-btn primary"
              disabled={scanId === null || changed || saving}
              title={
                changed ? "Save the rule before reviewing it" : undefined
              }
              onClick={() => onReview(provider)}
            >
              Review saved rule…
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}

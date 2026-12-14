import { useEffect, useId, useState } from "preact/hooks";
import { ChevronDown, CircleAlert, FolderOpen } from "lucide-preact";
import {
  canClean,
  canScan,
  desktop,
  shortPath,
  pickSource,
  providerNames,
  saveSettings,
} from "../../inventory";
import type { Coverage, Provider, Settings, Source } from "../../inventory";
import { issues } from "../../components/CoverageList";
import { ProviderIcon } from "../../components/ProviderIcon";

export function SourceStatus({
  enabled,
  coverage,
}: {
  enabled: boolean;
  coverage: Coverage | undefined;
}) {
  if (!enabled) return <p class="source-status">Not included in scans.</p>;
  if (desktop && !canScan)
    return (
      <p class="source-status">Scanning runs on macOS, Windows, and Linux.</p>
    );
  if (!coverage) return <p class="source-status">Not scanned yet.</p>;
  const problems = Object.entries(coverage.issues).filter(
    ([key]) => key in issues,
  );
  // A healthy source needs no caption; only exceptions are called out.
  if (coverage.recognized && !problems.length) return null;
  return (
    <div class="source-status warning">
      <CircleAlert size={12} aria-hidden="true" />
      <div>
        <span>
          {coverage.recognized
            ? "Last scan was incomplete:"
            : "Last scan could not read this source:"}
        </span>
        <ul>
          {problems.map(([key, count]) => (
            <li key={key}>
              {issues[key]}
              {count > 1 ? ` (${count})` : ""}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}

export const exclusionExamples: Record<Provider, string> = {
  codex: "sessions/2025",
  antigravity: "brain/<conversation-id>",
  gemini: "<project-hash>",
  claude: "projects/<folder>",
};

/** One provider in the Storage locations list. The switch and folder picker apply at once,
 * as in macOS System Settings; exclusions are typed, so they apply with Save. */
export function SourceRow({
  source,
  coverage,
  scopeRevision,
  hasSnapshot,
  onSave,
}: {
  source: Source;
  coverage: Coverage | undefined;
  scopeRevision: number;
  hasSnapshot: boolean;
  onSave: (settings: Settings) => void;
}) {
  const optionsId = useId();
  const savedExclusions = source.exclusions.join("\n");
  const [open, setOpen] = useState(false);
  const [exclusions, setExclusions] = useState(savedExclusions);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{
    text: string;
    error: boolean;
  } | null>(null);
  useEffect(() => setExclusions(savedExclusions), [savedExclusions]);
  const dirty = exclusions.trim() !== savedExclusions;
  const name = providerNames[source.provider];

  async function save(change: {
    candidateId?: number;
    enabled?: boolean;
    exclusions?: string;
  }) {
    setBusy(true);
    setFeedback(null);
    try {
      const next = await saveSettings(
        {
          provider: source.provider,
          candidateId: change.candidateId,
          enabled: change.enabled ?? source.enabled,
          exclusions: (change.exclusions ?? savedExclusions)
            .split("\n")
            .map((path) => path.trim())
            .filter(Boolean),
        },
        null,
      );
      onSave(next);
      if (hasSnapshot && next.scopeRevision !== scopeRevision)
        setFeedback({ text: "Scan again to refresh results.", error: false });
    } catch (error) {
      setFeedback({ text: String(error), error: true });
    } finally {
      setBusy(false);
    }
  }

  async function choose() {
    setBusy(true);
    try {
      const picked = await pickSource(source.provider);
      setBusy(false);
      if (picked) await save({ candidateId: picked.id });
    } catch (error) {
      setFeedback({ text: String(error), error: true });
      setBusy(false);
    }
  }

  return (
    <li class={`source-row${open ? " open" : ""}`}>
      <div class="source-main">
        <ProviderIcon provider={source.provider} size={20} />
        <div class="source-copy">
          <span class="source-title">
            <strong>{name}</strong>
            {!canClean(source.provider) && (
              <span class="entry-tag">Read-only</span>
            )}
          </span>
          <code class="path" title={source.root}>
            {shortPath(source.root)}
          </code>
        </div>
        <button
          type="button"
          class="disclosure-btn"
          aria-expanded={open}
          aria-controls={optionsId}
          onClick={() => setOpen(!open)}
        >
          <span>Options</span>
          <ChevronDown size={12} aria-hidden="true" />
        </button>
        <input
          type="checkbox"
          class="switch"
          aria-label={`Include ${name} in scans`}
          checked={source.enabled}
          disabled={!desktop || busy}
          onChange={(event) =>
            void save({ enabled: event.currentTarget.checked })
          }
        />
      </div>
      <div class="source-meta">
        <SourceStatus enabled={source.enabled} coverage={coverage} />
        {source.enabled && !canClean(source.provider) && (
          <p class="source-status">
            Read-only: AgentTrim measures it and never deletes from it.
          </p>
        )}
        {feedback && (
          <p
            class={feedback.error ? "feedback-error" : "feedback-ok"}
            role={feedback.error ? "alert" : "status"}
          >
            {feedback.text}
          </p>
        )}
      </div>
      {open && (
        <div class="source-options" id={optionsId}>
          <span class="option-label">Folder</span>
          <div class="option-value">
            <code class="path" title={source.root}>
              <bdi>{source.root}</bdi>
            </code>
            <button
              type="button"
              class="pill-btn"
              disabled={!desktop || busy}
              onClick={() => void choose()}
            >
              <FolderOpen size={13} aria-hidden="true" />
              <span>Change…</span>
            </button>
          </div>
          <label class="option-label" for={`${optionsId}-exclusions`}>
            Exclusions
          </label>
          <div class="option-value option-stack">
            <textarea
              id={`${optionsId}-exclusions`}
              rows={2}
              placeholder={exclusionExamples[source.provider]}
              disabled={!desktop || busy}
              value={exclusions}
              onInput={(event) => setExclusions(event.currentTarget.value)}
            />
            {dirty && (
              <div class="option-actions">
                <button
                  type="button"
                  class="pill-btn"
                  disabled={busy}
                  onClick={() => setExclusions(savedExclusions)}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  class="pill-btn primary"
                  disabled={!desktop || busy}
                  onClick={() => void save({ exclusions })}
                >
                  Save
                </button>
              </div>
            )}
          </div>
        </div>
      )}
    </li>
  );
}

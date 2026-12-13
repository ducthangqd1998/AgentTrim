import { useEffect, useId, useState } from "preact/hooks";
import { ChevronDown, Pin, RefreshCw } from "lucide-preact";
import {
  formatDate,
  formatSize,
  shortPath,
  planRetention,
  providerNames,
} from "../../inventory";
import type {
  Automation,
  Schedule,
  Group,
  Policy,
  ProjectRule,
  Provider,
  RetentionPlan,
} from "../../inventory";
import { SelectOption, Dropdown } from "../../components/Dropdown";
import { ProviderIcon } from "../../components/ProviderIcon";
import {
  ageLabel,
  ageOptions,
  sizeOptions,
  isActive,
  ruleValue,
  parseRuleValue,
  projectRuleOptions,
} from "./ruleOptions";

/** Projects with their own rule, with a way to return each to its provider's rule. */
export function ProjectRulesRow({
  rules,
  groups,
  onChange,
}: {
  rules: Record<string, ProjectRule>;
  /** The last real scan's groups, to tell which projects it still found. */
  groups: Group[] | null;
  onChange: (project: string, rule: ProjectRule | null) => Promise<void>;
}) {
  const optionsId = useId();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState("");
  const entries = Object.entries(rules).sort(([left], [right]) =>
    left.localeCompare(right),
  );
  const found = new Map<string, Provider[]>();
  for (const group of groups ?? []) {
    if (group.project === null || !rules[group.project]) continue;
    found.set(group.project, [
      ...(found.get(group.project) ?? []),
      group.provider,
    ]);
  }
  const kept = entries.filter(([, rule]) => rule.kind === "keep").length;
  const aged = entries.length - kept;
  const parts = [
    kept && `${kept.toLocaleString()} kept`,
    aged && `${aged.toLocaleString()} with their own age`,
  ].filter(Boolean);

  async function change(project: string, rule: ProjectRule | null) {
    setBusy(project);
    setError("");
    try {
      await onChange(project, rule);
    } catch (failure) {
      setError(String(failure));
    } finally {
      setBusy(null);
    }
  }

  return (
    <li class={`source-row${open ? " open" : ""}`}>
      <div class="source-main">
        <Pin size={18} class="automation-icon" aria-hidden="true" />
        <div class="source-copy">
          <strong>Project exceptions</strong>
          <span class="rule-preview">
            {entries.length ? `${parts.join(", ")}.` : "None."}
          </span>
        </div>
        {entries.length > 0 && (
          <button
            type="button"
            class="disclosure-btn"
            aria-expanded={open}
            aria-controls={optionsId}
            onClick={() => setOpen(!open)}
          >
            <span>Show</span>
            <ChevronDown size={12} aria-hidden="true" />
          </button>
        )}
      </div>
      {error && (
        <p class="feedback-error rule-note" role="alert">
          {error}
        </p>
      )}
      {open && entries.length > 0 && (
        <ul class="source-options project-rules" id={optionsId}>
          {entries.map(([project, rule]) => {
            const providers = found.get(project);
            return (
              <li key={project} class="project-rule-item">
                <div class="project-rule-copy">
                  <code class="path" title={project}>
                    <bdi>{shortPath(project)}</bdi>
                  </code>
                  {providers ? (
                    <span class="project-rule-providers">
                      {providers.map((provider) => (
                        <ProviderIcon
                          key={provider}
                          provider={provider}
                          size={12}
                        />
                      ))}
                    </span>
                  ) : (
                    groups && (
                      <span class="project-rule-missing">
                        Not in the last scan
                      </span>
                    )
                  )}
                </div>
                <span class={`project-rule${busy === project ? " busy" : ""}`}>
                  <Dropdown
                    label={`Cleanup rules for ${shortPath(project)}`}
                    value={ruleValue(rule)}
                    options={projectRuleOptions}
                    align="right"
                    onChange={(value) =>
                      void change(project, parseRuleValue(value))
                    }
                  />
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </li>
  );
}

/** One provider's cleanup rule: an age limit, a size limit, and a live preview. */
export function RuleRow({
  provider,
  policy,
  enabled,
  projectAges,
  rulesKey,
  scanId,
  onChange,
  onReview,
}: {
  provider: Provider;
  policy: Policy;
  enabled: boolean;
  /** Some project has its own age, which applies here even without a rule. */
  projectAges: boolean;
  /** Changes whenever a project rule does, so the preview refreshes. */
  rulesKey: string;
  /** The snapshot to preview against, or null before a real scan. */
  scanId: number | null;
  onChange: (policy: Policy) => Promise<void>;
  onReview: () => void;
}) {
  const [plan, setPlan] = useState<RetentionPlan | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const key = JSON.stringify(policy) + rulesKey;
  useEffect(() => {
    setPlan(null);
    setError("");
    if (scanId === null || !enabled) return;
    let live = true;
    planRetention(scanId, provider)
      .then((next) => live && setPlan(next))
      .catch((failure) => live && setError(String(failure)));
    return () => {
      live = false;
    };
  }, [scanId, provider, key, enabled]);

  async function change(next: Policy) {
    setSaving(true);
    setError("");
    try {
      await onChange(next);
    } catch (failure) {
      setError(String(failure));
    } finally {
      setSaving(false);
    }
  }

  const active = isActive(policy);
  const name = providerNames[provider];
  let preview = "";
  if (!enabled) preview = "Source disabled.";
  else if (!active && !projectAges) preview = "";
  else if (scanId === null) preview = "Scan to preview.";
  else if (!plan) preview = "Checking…";
  else if (!plan.count) preview = active ? "Nothing to delete." : "";
  else
    preview = `${plan.count.toLocaleString()} ${plan.count === 1 ? "conversation" : "conversations"} · ${formatSize(plan.bytes)} · ${plan.projects.length.toLocaleString()} ${plan.projects.length === 1 ? "project" : "projects"}`;
  if (plan && plan.excluded > 0)
    preview += `${preview ? " · " : ""}${plan.excluded.toLocaleString()} kept by exclusions`;
  const ownAge = plan?.providerAgeDays ?? null;
  const hasAction = !!(plan && plan.count > 0);
  const inlineNote =
    ownAge !== null
      ? `Claude Code auto-deletes after ${ageLabel(ownAge)}${
          policy.maxAgeDays !== null && policy.maxAgeDays >= ownAge
            ? " (overrides this limit)"
            : ""
        }.`
      : null;
  return (
    <li class="source-row rule-row">
      <div class="source-main rule-main">
        <ProviderIcon provider={provider} size={20} />
        <div class="source-copy">
          <strong>{name}</strong>
        </div>
        <div class="rule-controls">
          <span class="rule-field">
            <span aria-hidden="true">Delete after</span>
            <Dropdown
              label={`Delete ${name} conversations not modified in`}
              value={
                policy.maxAgeDays === null ? "off" : String(policy.maxAgeDays)
              }
              options={ageOptions}
              align="right"
              onChange={(value) =>
                void change({
                  ...policy,
                  maxAgeDays: value === "off" ? null : Number(value),
                })
              }
            />
          </span>
          <span class="rule-field">
            <span aria-hidden="true">Size limit</span>
            <Dropdown
              label={`Size limit for ${name}`}
              value={policy.maxMib === null ? "off" : String(policy.maxMib)}
              options={sizeOptions}
              align="right"
              onChange={(value) =>
                void change({
                  ...policy,
                  maxMib: value === "off" ? null : Number(value),
                })
              }
            />
          </span>
        </div>
      </div>
      {(saving || preview || hasAction || inlineNote) && (
        <div class={`source-meta rule-meta${hasAction ? " has-action" : ""}`}>
          <p class="rule-preview" aria-live="polite">
            {saving ? (
              "Saving…"
            ) : (
              <>
                {preview}
                {plan && plan.overCap && policy.maxMib !== null && (
                  <> · Protected conversations stay above the limit.</>
                )}
                {inlineNote && (
                  <>
                    {preview ? " · " : ""}
                    {inlineNote}
                  </>
                )}
              </>
            )}
          </p>
          {hasAction && (
            <button
              type="button"
              class="pill-btn"
              disabled={saving}
              onClick={onReview}
            >
              Review…
            </button>
          )}
        </div>
      )}
      {error && (
        <p class="feedback-error rule-note" role="alert">
          {error}
        </p>
      )}
    </li>
  );
}

export const scheduleOptions: readonly SelectOption<Schedule>[] = [
  { value: "off", label: "Only when I apply them" },
  { value: "launch", label: "When AgentTrim opens" },
  { value: "daily", label: "Daily while open" },
];

export const spaceOptions: readonly SelectOption<string>[] = [
  { value: "any", label: "Always" },
  ...[10, 20, 50, 100].map((gib) => ({
    value: String(gib),
    label: `Below ${gib} GiB free`,
  })),
];

/** When rules run without being applied by hand, and what the last run did. */
export function AutomationRow({
  automation,
  hasRules,
  onChange,
}: {
  automation: Automation;
  hasRules: boolean;
  onChange: (schedule: Schedule, lowSpaceGib: number | null) => Promise<void>;
}) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  async function change(schedule: Schedule, lowSpaceGib: number | null) {
    setSaving(true);
    setError("");
    try {
      await onChange(schedule, lowSpaceGib);
    } catch (failure) {
      setError(String(failure));
    } finally {
      setSaving(false);
    }
  }
  const last = automation.lastResult;
  let status = "";
  if (automation.schedule === "off") status = "";
  else if (!hasRules) status = "No active rules above.";
  else if (!automation.lastRun || !last) status = "Not run yet.";
  else {
    status = `Last run ${formatDate(automation.lastRun)}: ${
      last.deleted
        ? `deleted ${last.deleted.toLocaleString()} ${last.deleted === 1 ? "conversation" : "conversations"} (${formatSize(String(last.bytes))})`
        : "nothing to delete"
    }.`;
    if (last.failed) status += ` ${last.failed.toLocaleString()} not deleted.`;
    if (last.kept)
      status += ` ${last.kept.toLocaleString()} kept by exclusions or unknown project.`;
    for (const skip of last.skipped)
      status += ` Skipped ${providerNames[skip.provider]}: ${skip.reason}`;
  }
  return (
    <li class="source-row rule-row automation-row">
      <div class="source-main rule-main">
        <RefreshCw size={18} class="automation-icon" aria-hidden="true" />
        <div class="source-copy">
          <strong>Run rules</strong>
        </div>
        <div class="rule-controls">
          <Dropdown
            label="When cleanup rules run"
            value={automation.schedule}
            options={scheduleOptions}
            align="right"
            onChange={(value) => void change(value, automation.lowSpaceGib)}
          />
          {automation.schedule !== "off" && (
            <Dropdown
              label="Only when free space is low"
              value={
                automation.lowSpaceGib === null
                  ? "any"
                  : String(automation.lowSpaceGib)
              }
              options={spaceOptions}
              align="right"
              onChange={(value) =>
                void change(
                  automation.schedule,
                  value === "any" ? null : Number(value),
                )
              }
            />
          )}
        </div>
      </div>
      {(saving || status) && (
        <div class="source-meta rule-meta">
          <p class="rule-preview" aria-live="polite">
            {saving ? "Saving…" : status}
          </p>
        </div>
      )}
      {error && (
        <p class="feedback-error rule-note" role="alert">
          {error}
        </p>
      )}
    </li>
  );
}

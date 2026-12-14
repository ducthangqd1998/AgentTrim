import { savedAppearance, useAppearance } from "./hooks/useAppearance";
import { useAutomation } from "./hooks/useAutomation";
import { useScan } from "./hooks/useScan";
import { useEffect, useRef, useState } from "preact/hooks";
import {
  ArrowLeft,
  ArrowUpRight,
  BarChart3,
  Check,
  ChevronDown,
  ChevronRight,
  CircleAlert,
  History as HistoryIcon,
  Monitor,
  Moon,
  RefreshCw,
  Search,
  Settings2,
  Sun,
  X,
} from "lucide-preact";
import {
  compareGroups,
  defaults,
  emptyPolicy,
  KEEP_NEWEST,
  canClean,
  canScan,
  clearStorageHistory,
  desktop,
  modAria,
  modKey,
  platform,
  platformNames,
  formatSize,
  getSettings,
  groupLabels,
  providerNames,
  providers,
  runAutoCleanup,
  sample,
  saveAutomation,
  savePin,
  pinnedIds,
  saveProjectRule,
  saveRetention,
  saveSettings,
} from "./inventory";
import type {
  Accent,
  Appearance,
  Group,
  Policy,
  ProjectRule,
  Provider,
  Recommendations,
  Settings,
  Sort,
  Theme,
} from "./inventory";
import logoIcon from "./assets/logo.png";
import { CoverageList } from "./components/CoverageList";
import { CleanupHistory } from "./features/history/CleanupHistory";
import { StorageTrends } from "./features/history/StorageTrends";
import { Suggestions } from "./features/projects/Suggestions";
import {
  activeSuggestionSummary,
  SuggestionDetail,
  suggestionTitle,
} from "./features/projects/SuggestionDetail";
import { CleanupSimulator } from "./features/settings/CleanupSimulator";
import { SelectOption, Dropdown } from "./components/Dropdown";
import { ProviderIcon } from "./components/ProviderIcon";
import {
  sortOptions,
  scannedLabel,
  groupKey,
  dragRegion,
} from "./components/shared";
import { RetentionDialog } from "./features/cleanup/RetentionDialog";
import { autoNotice, cleanupNotice } from "./features/cleanup/notices";
import { Unavailable, AnalyticsStrip } from "./features/projects/Overview";
import { ProjectDetail } from "./features/projects/ProjectDetail";
import { ProjectTable } from "./features/projects/ProjectTable";
import {
  ProjectRulesRow,
  RuleRow,
  AutomationRow,
} from "./features/settings/RuleRows";
import { SourceRow } from "./features/settings/SourceRow";
import { isActive } from "./features/settings/ruleOptions";

const themeOptions = [
  { id: "system", label: "System", icon: Monitor },
  { id: "light", label: "Light", icon: Sun },
  { id: "dark", label: "Dark", icon: Moon },
] as const;

const accentOptions: readonly SelectOption<Accent>[] = [
  { value: "blue", label: "Blue", swatch: "#3186ff" },
  { value: "sky", label: "Sky", swatch: "#0ea5e9" },
  { value: "emerald", label: "Mint", swatch: "#00b95c" },
  { value: "amber", label: "Solar", swatch: "#ff8a00" },
  { value: "coral", label: "Coral", swatch: "#fc413d" },
  { value: "graphite", label: "Carbon", swatch: "#1c1f26" },
];

const providerFilterOptions: readonly SelectOption<Provider | "all">[] = [
  { value: "all", label: "All providers" },
  { value: "codex", label: "Codex", provider: "codex" },
  { value: "antigravity", label: "Antigravity App", provider: "antigravity" },
  { value: "claude", label: "Claude Code", provider: "claude" },
  { value: "gemini", label: "Gemini CLI", provider: "gemini" },
];

export function App() {
  const [view, setView] = useState<"projects" | "history" | "settings">(
    "projects",
  );
  const [settings, setSettings] = useState<Settings>(() => ({
    ...defaults,
    appearance: savedAppearance() ?? defaults.appearance,
  }));
  const [demo, setDemo] = useState(!desktop);
  // Its callbacks run after render, once the state they set exists.
  const launched = useRef(false);
  const scanner = useScan({
    onNotice: (next) => setNotice(next),
    onSnapshot: (next) =>
      // Stay on the open group when it still exists in the new snapshot.
      setGroup((open) =>
        open
          ? (next?.groups.find((item) => groupKey(item) === groupKey(open)) ??
            null)
          : null,
      ),
    onCancelled: () => requestAnimationFrame(() => scanButton.current?.focus()),
    refreshOnFocus:
      desktop &&
      launched.current &&
      canScan &&
      !demo &&
      settings.scanOnOpen &&
      !settings.readWarning,
  });
  const { snapshot, scanning, progress, failure } = scanner;
  const [group, setGroup] = useState<Group | null>(null);
  const [provider, setProvider] = useState<Provider | "all">("all");
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<Sort>("size");
  const [ruleDialog, setRuleDialog] = useState<{
    provider: Provider;
    project?: string;
  } | null>(null);
  const policyOf = (id: Provider): Policy =>
    settings.retention?.[id] ?? emptyPolicy;
  async function savePolicy(id: Provider, policy: Policy) {
    setSettings(await saveRetention(id, policy));
  }
  const projectRules = settings.projects ?? {};
  // A project's own age deletes under any provider, even one without a rule.
  const projectAges = Object.values(projectRules).some(
    (rule) => rule.kind === "maxAge",
  );
  function openProject(id: Provider, project: string | null) {
    const found = report?.groups.find(
      (row) => row.provider === id && row.project === project,
    );
    if (!found) return;
    setView("projects");
    setReviewingSuggestions(null);
    setGroup(found);
  }
  async function saveRule(project: string, rule: ProjectRule | null) {
    setSettings(await saveProjectRule(project, rule));
  }
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(
    null,
  );
  const [dismissedPartialId, setDismissedPartialId] = useState<number | null>(
    null,
  );
  const [sourcesOpen, setSourcesOpen] = useState(true);
  const [projectsOpen, setProjectsOpen] = useState(true);
  const [reviewingSuggestions, setReviewingSuggestions] =
    useState<Recommendations | null>(null);
  const [savingAppearance, setSavingAppearance] = useState(false);
  const scanButton = useRef<HTMLButtonElement>(null);
  const detailHeading = useRef<HTMLHeadingElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const report = demo ? sample : snapshot;

  // Keyboard shortcuts: Command on macOS, Control elsewhere. Read the latest state via a ref
  // so the listener is registered once.
  const shortcuts = useRef<(event: KeyboardEvent) => void>(() => {});
  shortcuts.current = (event) => {
    const mod = platform === "macos" ? event.metaKey : event.ctrlKey;
    if (!mod || event.altKey || event.shiftKey) return;
    const key = event.key.toLowerCase();
    if (key === "r") {
      // Also stops the WebView from reloading the page.
      event.preventDefault();
      if (canScan && !scanning) void scan();
    } else if (key === "f" && report) {
      event.preventDefault();
      setView("projects");
      setReviewingSuggestions(null);
      setGroup(null);
      requestAnimationFrame(() => searchInput.current?.focus());
    } else if (key === ",") {
      event.preventDefault();
      setView("settings");
    } else if (key === "[" && view === "projects" && (group || reviewingSuggestions)) {
      event.preventDefault();
      if (group) setGroup(null);
      else setReviewingSuggestions(null);
    }
  };
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => shortcuts.current(event);
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);
  const stale =
    !demo && report && report.scopeRevision !== settings.scopeRevision;

  useEffect(() => {
    if (!desktop) return;
    // Show the last session's results at once, then refresh them in the background.
    void Promise.all([
      getSettings().then((next) => {
        setSettings(next);
        return next;
      }),
      scanner.restore(),
    ])
      .then(([next]) => {
        if (next.scanOnOpen && !next.readWarning && canScan)
          void scanNow.current(null, true);
      })
      .catch((error) => setNotice({ text: String(error), error: true }))
      .finally(() => (launched.current = true));
  }, []);

  // Scheduled cleanup: the backend decides whether a run is due; this reports the result.
  const automation = useAutomation({
    enabled: desktop && canScan,
    scanning,
    check: async () => {
      const result = await runAutoCleanup();
      if (!result) return;
      setSettings(await getSettings());
      const message = autoNotice(result);
      if (result.deleted > 0 || result.failed > 0) void scan(message);
      else if (result.skipped.length) setNotice(message);
    },
    onError: (error) =>
      setNotice({ text: `Automatic cleanup: ${String(error)}`, error: true }),
  });

  useAppearance(settings.appearance);

  // Focus follows navigation, not snapshot refreshes of the same group.
  const groupId = group ? groupKey(group) : null;
  useEffect(() => {
    if (groupId) detailHeading.current?.focus();
  }, [groupId]);

  const suggestionScanId = reviewingSuggestions?.scanId ?? null;
  useEffect(() => {
    if (suggestionScanId !== null) detailHeading.current?.focus();
  }, [suggestionScanId]);

  useEffect(() => {
    if (
      reviewingSuggestions &&
      (!report || report.scanId !== reviewingSuggestions.scanId)
    ) {
      setReviewingSuggestions(null);
    }
  }, [report?.scanId]);

  /** Starts a scan; the browser preview's sample groups do not exist in a real one. */
  function scan(
    after: { text: string; error: boolean } | null = null,
    background = false,
  ) {
    if (demo) setGroup(null);
    setDemo(false);
    return scanner.scan(after, background);
  }

  const scanNow = useRef(scan);
  scanNow.current = scan;
  const cancel = scanner.cancel;

  async function changeAppearance(appearance: Appearance) {
    if (!desktop) {
      setSettings({ ...settings, appearance });
      return;
    }
    setSavingAppearance(true);
    try {
      setSettings(await saveSettings(null, appearance));
    } catch (error) {
      setNotice({ text: String(error), error: true });
    } finally {
      setSavingAppearance(false);
    }
  }

  const sortedBySize = report
    ? [...report.groups].sort((a, b) => compareGroups(a, b, "size"))
    : [];

  const label = groupLabels(report?.groups ?? []);

  const providerTotals = providers
    .filter(
      (id) =>
        report &&
        (report.sources.some((source) => source.provider === id) || demo),
    )
    .map((id) => {
      const source = report?.sources.find((item) => item.provider === id);
      const matching =
        report?.groups.filter((item) => item.provider === id) ?? [];
      const total = matching.reduce(
        (sum, item) => sum + BigInt(item.bytes),
        0n,
      );
      const conversations = matching.reduce((sum, item) => sum + item.count, 0);
      const fraction =
        !report || BigInt(report.bytes) === 0n
          ? 0
          : Number((total * 100_000n) / BigInt(report.bytes)) / 1000;
      return { id, source, total, conversations, fraction };
    });

  const filteredGroups = report
    ? report.groups
        .filter(
          (item) =>
            (provider === "all" || provider === item.provider) &&
            `${label(item)} ${item.project ?? ""}`
              .toLocaleLowerCase()
              .includes(search.trim().toLocaleLowerCase()),
        )
        .sort((left, right) => compareGroups(left, right, sort))
    : [];

  return (
    <div class="workspace">
      <a class="skip-link" href="#main">
        Skip to content
      </a>

      <aside class="sidebar" {...dragRegion}>
        <div class="sidebar-brand" {...dragRegion}>
          <img
            src={logoIcon}
            alt=""
            width={20}
            height={20}
            class="brand-logo"
            aria-hidden="true"
          />
          <span>AgentTrim</span>
        </div>

        <nav class="sidebar-nav" aria-label="Main navigation">
          <button
            class="nav-item"
            aria-current={view === "projects" ? "page" : undefined}
            onClick={() => {
              setView("projects");
              setReviewingSuggestions(null);
              setGroup(null);
              setProvider("all");
            }}
          >
            <span class="nav-badge nav-badge-accent" aria-hidden="true">
              <BarChart3 size={12} strokeWidth={2.2} />
            </span>
            <span>Overview</span>
          </button>
          <button
            class="nav-item"
            aria-current={view === "history" ? "page" : undefined}
            onClick={() => setView("history")}
          >
            <span class="nav-badge nav-badge-neutral" aria-hidden="true">
              <HistoryIcon size={12} strokeWidth={2.2} />
            </span>
            <span>History</span>
          </button>
          <button
            class="nav-item"
            aria-current={view === "settings" ? "page" : undefined}
            title={`Settings (${modKey},)`}
            aria-keyshortcuts={`${modAria}+,`}
            onClick={() => setView("settings")}
          >
            <span class="nav-badge nav-badge-neutral" aria-hidden="true">
              <Settings2 size={12} strokeWidth={2.2} />
            </span>
            <span>Settings</span>
          </button>
        </nav>

        {report && (
          <div class="sidebar-tree" aria-label="Storage breakdown">
            <div class="sidebar-group">
              <button
                type="button"
                class="sidebar-section-toggle"
                aria-expanded={sourcesOpen}
                onClick={() => setSourcesOpen((v) => !v)}
              >
                <ChevronDown
                  size={11}
                  class={`section-chevron ${sourcesOpen ? "" : "collapsed"}`}
                  aria-hidden="true"
                />
                <span>Sources</span>
              </button>
              {sourcesOpen && (
                <>
                  {providerTotals.map(({ id, source, total }) => (
                    <button
                      key={id}
                      class="tree-row"
                      aria-current={
                        view === "projects" &&
                        !group &&
                        !reviewingSuggestions &&
                        provider === id
                          ? "true"
                          : undefined
                      }
                      onClick={() => {
                        setView("projects");
                        setReviewingSuggestions(null);
                        setGroup(null);
                        setProvider(id);
                      }}
                    >
                      <ProviderIcon provider={id} size={14} />
                      <span class="tree-name">{providerNames[id]}</span>
                      <span class="tree-size">
                        {source && !source.recognized ? (
                          <Unavailable />
                        ) : (
                          formatSize(total)
                        )}
                      </span>
                    </button>
                  ))}
                </>
              )}
            </div>

            {sortedBySize.length > 0 && (
              <div class="sidebar-group">
                <button
                  type="button"
                  class="sidebar-section-toggle"
                  aria-expanded={projectsOpen}
                  onClick={() => setProjectsOpen((v) => !v)}
                >
                  <ChevronDown
                    size={11}
                    class={`section-chevron ${projectsOpen ? "" : "collapsed"}`}
                    aria-hidden="true"
                  />
                  <span>Projects</span>
                </button>
                {projectsOpen &&
                  sortedBySize.map((item) => {
                    const key = groupKey(item);
                    const active =
                      view === "projects" && group && groupKey(group) === key;
                    return (
                      <button
                        key={key}
                        class="tree-row"
                        title={`${item.project ?? label(item)} (${providerNames[item.provider]})`}
                        aria-current={active ? "true" : undefined}
                        onClick={() => {
                          setView("projects");
                          setReviewingSuggestions(null);
                          setGroup(item);
                        }}
                      >
                        <ProviderIcon provider={item.provider} size={13} />
                        <span class="tree-name">{label(item)}</span>
                        <span class="tree-size">{formatSize(item.bytes)}</span>
                      </button>
                    );
                  })}
              </div>
            )}
          </div>
        )}
      </aside>

      <main id="main" class="main" tabIndex={-1}>
        <header class="toolbar" {...dragRegion}>
          <div class="toolbar-left" {...dragRegion}>
            {view === "settings" ? (
              <h1 class="toolbar-title">Settings</h1>
            ) : view === "history" ? (
              <h1 class="toolbar-title">History</h1>
            ) : group ? (
              <nav class="breadcrumb" aria-label="Breadcrumb">
                <button
                  class="breadcrumb-link"
                  title={`Back to Overview (${modKey}[)`}
                  aria-keyshortcuts={`${modAria}+[`}
                  onClick={() => setGroup(null)}
                >
                  <ArrowLeft size={13} aria-hidden="true" />
                  <span>Overview</span>
                </button>
              </nav>
            ) : reviewingSuggestions ? (
              <nav class="breadcrumb" aria-label="Breadcrumb">
                <button
                  class="breadcrumb-link"
                  title={`Back to Storage Overview (${modKey}[)`}
                  aria-keyshortcuts={`${modAria}+[`}
                  onClick={() => setReviewingSuggestions(null)}
                >
                  <ArrowLeft size={13} aria-hidden="true" />
                  <span>Storage Overview</span>
                </button>
                {(() => {
                  const summary = activeSuggestionSummary(
                    reviewingSuggestions,
                    provider,
                  );
                  return summary.active ? (
                    <span class="breadcrumb-current">
                      <h1
                        ref={detailHeading}
                        tabIndex={-1}
                        class="breadcrumb-title"
                      >
                        {suggestionTitle(summary.active)}
                      </h1>
                      {summary.count > 0 && (
                        <span class="breadcrumb-meta num">
                          {formatSize(summary.bytes)}
                        </span>
                      )}
                    </span>
                  ) : null;
                })()}
              </nav>
            ) : (
              <span class="toolbar-title" {...dragRegion}>
                {provider === "all"
                  ? "Storage Overview"
                  : providerNames[provider]}
              </span>
            )}
            {demo && view !== "settings" && <span class="badge">Sample</span>}
          </div>

          <div class="toolbar-right">
            {view === "projects" && !group && !reviewingSuggestions && report && (
              <>
                <Dropdown
                  label="Filter by provider"
                  value={provider}
                  options={providerFilterOptions}
                  onChange={setProvider}
                />
                <Dropdown
                  label="Sort projects"
                  value={sort}
                  options={sortOptions}
                  onChange={setSort}
                />
                <label class="tb-search">
                  <Search size={13} aria-hidden="true" />
                  <input
                    ref={searchInput}
                    aria-label="Find projects"
                    aria-keyshortcuts={`${modAria}+F`}
                    placeholder="Search…"
                    value={search}
                    onInput={(event) => setSearch(event.currentTarget.value)}
                  />
                  {!search && (
                    <kbd class="search-kbd" aria-hidden="true">
                      {modKey}F
                    </kbd>
                  )}
                  {search && (
                    <button
                      type="button"
                      class="search-clear"
                      aria-label="Clear search"
                      onClick={() => setSearch("")}
                    >
                      <X size={12} aria-hidden="true" />
                    </button>
                  )}
                </label>
              </>
            )}

            {view === "projects" && demo && desktop && snapshot && (
              <button class="tb-btn" onClick={() => setDemo(false)}>
                Return to scan
              </button>
            )}

            {scanning ? (
              <button
                class="tb-btn"
                onClick={() => void cancel()}
                disabled={!progress}
              >
                Cancel scan
              </button>
            ) : (
              canScan && (
                <button
                  ref={scanButton}
                  class="tb-btn primary"
                  title={`Scan (${modKey}R)`}
                  aria-keyshortcuts={`${modAria}+R`}
                  onClick={() => void scan()}
                >
                  <RefreshCw size={13} aria-hidden="true" />
                  <span>{snapshot ? "Rescan" : "Scan now"}</span>
                </button>
              )
            )}
          </div>
        </header>

        {scanning && (
          <div class="status-strip" role="status">
            <span class="spinner" aria-hidden="true" />
            <span>
              {progress
                ? `Scanning ${providerNames[progress.provider]} · ${progress.count.toLocaleString()} filesystem entries checked`
                : "Starting scan…"}
            </span>
            {snapshot && (
              <span class="strip-muted">Showing previous snapshot</span>
            )}
          </div>
        )}

        {notice && (
          <div
            class={`status-strip ${notice.error ? "warning" : ""}`}
            role={notice.error ? "alert" : "status"}
          >
            {notice.error ? (
              <CircleAlert size={14} aria-hidden="true" />
            ) : (
              <Check size={14} aria-hidden="true" />
            )}
            <span>{notice.text}</span>
            <button
              type="button"
              class="dismiss-btn"
              aria-label="Dismiss notification"
              onClick={() => setNotice(null)}
            >
              <X size={13} aria-hidden="true" />
            </button>
          </div>
        )}

        {settings.readWarning && (
          <div class="status-strip warning" role="alert">
            <CircleAlert size={14} aria-hidden="true" />
            <span>
              Settings could not be read. Review and save a source before
              scanning.
            </span>
          </div>
        )}

        {failure.length > 0 && (
          <div class="strip-block">
            <CoverageList sources={failure} />
          </div>
        )}

        <div class={`content ${view === "projects" ? "" : "content-settings"}`}>
          {view === "history" ? (
            <div class="settings-view">
              <StorageTrends
                demo={demo}
                inSnapshot={(id, project) =>
                  !!report?.groups.some(
                    (row) => row.provider === id && row.project === project,
                  )
                }
                onOpenProject={openProject}
              />
              <CleanupHistory demo={demo} />
            </div>
          ) : view === "settings" ? (
            <div class="settings-view">
              <section class="settings-block">
                <h2>Appearance</h2>
                <div class="settings-card">
                  <div class="setting-row">
                    <div class="setting-copy">
                      <strong>Theme</strong>
                    </div>
                    <div class="segment" role="group" aria-label="Theme">
                      {themeOptions.map(({ id, label, icon: Icon }) => (
                        <button
                          key={id}
                          disabled={savingAppearance}
                          aria-pressed={settings.appearance.theme === id}
                          onClick={() =>
                            void changeAppearance({
                              ...settings.appearance,
                              theme: id as Theme,
                            })
                          }
                        >
                          <Icon size={13} aria-hidden="true" />
                          <span>{label}</span>
                        </button>
                      ))}
                    </div>
                  </div>
                  <div class="setting-row">
                    <div class="setting-copy">
                      <strong>Accent color</strong>
                    </div>
                    <Dropdown
                      label="Accent color"
                      value={settings.appearance.accent ?? "blue"}
                      options={accentOptions}
                      align="right"
                      disabled={savingAppearance}
                      onChange={(accent) =>
                        void changeAppearance({
                          ...settings.appearance,
                          accent,
                        })
                      }
                    />
                  </div>
                  <label class="setting-row">
                    <span class="setting-copy">
                      <strong>Transparency</strong>
                      <span class="muted-caption">
                        Translucent sidebar and toolbar.
                      </span>
                    </span>
                    <input
                      type="checkbox"
                      class="switch"
                      checked={settings.appearance.transparency}
                      disabled={savingAppearance}
                      onChange={(event) =>
                        void changeAppearance({
                          ...settings.appearance,
                          transparency: event.currentTarget.checked,
                        })
                      }
                    />
                  </label>
                </div>
              </section>

              <section class="settings-block">
                <h2>Storage locations</h2>
                <ul class="settings-card source-list">
                  {settings.sources.map((source) => (
                    <SourceRow
                      key={source.provider}
                      source={source}
                      coverage={
                        failure.find(
                          (item) => item.provider === source.provider,
                        ) ??
                        snapshot?.sources.find(
                          (item) => item.provider === source.provider,
                        )
                      }
                      scopeRevision={settings.scopeRevision}
                      hasSnapshot={snapshot !== null}
                      onSave={setSettings}
                    />
                  ))}
                </ul>
                {!desktop && (
                  <p class="settings-footnote">
                    Open the desktop app to change folders or start a scan.
                  </p>
                )}
                {desktop && (
                  <div class="settings-card scan-on-open">
                    <label class="setting-row">
                      <span class="setting-copy">
                        <strong>Scan automatically</strong>
                        <span class="muted-caption">
                          On launch, and when returning after 15 minutes.
                        </span>
                      </span>
                      <input
                        type="checkbox"
                        class="switch"
                        checked={settings.scanOnOpen ?? true}
                        disabled={settings.readWarning}
                        onChange={(event) => {
                          const on = event.currentTarget.checked;
                          void saveSettings(null, null, on)
                            .then(setSettings)
                            .catch((error) =>
                              setNotice({ text: String(error), error: true }),
                            );
                        }}
                      />
                    </label>
                  </div>
                )}
              </section>

              {desktop && (
                <section class="settings-block">
                  <h2>History</h2>
                  <div class="settings-card">
                    <div class="setting-row">
                      <div class="setting-copy">
                        <strong>Storage history</strong>
                        <p>Daily totals for trends; scans and rules stay.</p>
                      </div>
                      <button
                        type="button"
                        class="pill-btn"
                        onClick={() =>
                          void clearStorageHistory().then(
                            () =>
                              setNotice({
                                text: "Storage history cleared.",
                                error: false,
                              }),
                            (error) =>
                              setNotice({ text: String(error), error: true }),
                          )
                        }
                      >
                        Clear history
                      </button>
                    </div>
                  </div>
                </section>
              )}

              {desktop && (
                <section class="settings-block">
                  <h2>Cleanup rules</h2>
                  <ul class="settings-card source-list">
                    {settings.sources
                      .filter((source) => canClean(source.provider))
                      .map((source) => (
                        <RuleRow
                          key={source.provider}
                          provider={source.provider}
                          policy={policyOf(source.provider)}
                          enabled={source.enabled}
                          projectAges={projectAges}
                          rulesKey={JSON.stringify(projectRules)}
                          scanId={
                            snapshot && !demo && !snapshot.restored
                              ? snapshot.scanId
                              : null
                          }
                          onChange={(policy) =>
                            savePolicy(source.provider, policy)
                          }
                          onReview={() =>
                            setRuleDialog({ provider: source.provider })
                          }
                        />
                      ))}
                    <ProjectRulesRow
                      rules={projectRules}
                      groups={snapshot && !demo ? snapshot.groups : null}
                      onChange={saveRule}
                    />
                    <AutomationRow
                      automation={settings.automation ?? defaults.automation}
                      hasRules={settings.sources.some(
                        (source) =>
                          source.enabled &&
                          (projectAges || isActive(policyOf(source.provider))),
                      )}
                      onChange={async (schedule, lowSpaceGib) => {
                        setSettings(
                          await saveAutomation(schedule, lowSpaceGib),
                        );
                        if (schedule !== "off") automation.request();
                      }}
                    />
                  </ul>
                  <p class="settings-footnote">
                    Keeps the {KEEP_NEWEST} newest per project and anything from
                    the last 24h. Deletions go to Trash.
                  </p>
                </section>
              )}

              {desktop &&
                settings.sources.some(
                  (source) => source.enabled && canClean(source.provider),
                ) && (
                  <CleanupSimulator
                    providers={settings.sources
                      .filter(
                        (source) => source.enabled && canClean(source.provider),
                      )
                      .map((source) => source.provider)}
                    scanId={
                      snapshot && !demo && !snapshot.restored
                        ? snapshot.scanId
                        : null
                    }
                    policyOf={policyOf}
                    scheduled={
                      (settings.automation ?? defaults.automation).schedule !==
                      "off"
                    }
                    onSave={savePolicy}
                    onReview={(id) => setRuleDialog({ provider: id })}
                  />
                )}
            </div>
          ) : group && report ? (
            <ProjectDetail
              key={`${report.scanId}:${groupKey(group)}`}
              group={group}
              label={label(group)}
              report={report}
              demo={demo}
              heading={detailHeading}
              busy={
                scanning
                  ? "Wait for the scan to finish"
                  : report.restored
                    ? "Scan again before deleting: these results are from an earlier session"
                    : null
              }
              onCleaned={(result) => void scan(cleanupNotice(result))}
              rule={
                group.project === null
                  ? null
                  : (projectRules[group.project] ?? null)
              }
              inheritedPolicy={policyOf(group.provider)}
              pinned={pinnedIds(settings, group.provider)}
              onPin={
                desktop && !demo
                  ? async (id, next) =>
                      setSettings(
                        await savePin(report.scanId, group.provider, id, next),
                      )
                  : undefined
              }
              onRuleChange={
                desktop && !demo && group.project !== null
                  ? (rule) => saveRule(group.project as string, rule)
                  : undefined
              }
              onReviewRule={
                desktop &&
                !demo &&
                !report.restored &&
                group.project !== null &&
                canClean(group.provider)
                  ? () =>
                      setRuleDialog({
                        provider: group.provider,
                        project: group.project as string,
                      })
                  : undefined
              }
            />
          ) : reviewingSuggestions && report ? (
            <SuggestionDetail
              key={reviewingSuggestions.scanId}
              recommendations={reviewingSuggestions}
              initialProvider={provider}
              heading={detailHeading}
              hideHeader
              busy={
                scanning
                  ? "Wait for the scan to finish"
                  : report.restored
                    ? "Scan again before deleting: these results are from an earlier session"
                    : null
              }
              onOpenProject={openProject}
              onCleaned={(result) => {
                setReviewingSuggestions(null);
                void scan(cleanupNotice(result));
              }}
            />
          ) : report ? (
            <div class="overview-view">
              <h1 class="sr-only">Storage overview</h1>

              {stale && (
                <div class="inline-alert warning" role="status">
                  <CircleAlert size={14} aria-hidden="true" />
                  <span>
                    Sources changed since this scan. Rescan to refresh results.
                  </span>
                </div>
              )}

              {report.partial && dismissedPartialId !== report.scanId && (
                <div class="inline-alert warning" role="status">
                  <CircleAlert size={14} aria-hidden="true" />
                  <span>Some storage could not be scanned.</span>
                  <button class="link-btn" onClick={() => setView("settings")}>
                    Review sources <ArrowUpRight size={13} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    class="dismiss-btn"
                    aria-label="Dismiss scan coverage warning"
                    onClick={() => setDismissedPartialId(report.scanId)}
                  >
                    <X size={13} aria-hidden="true" />
                  </button>
                </div>
              )}

              <AnalyticsStrip
                report={report}
                demo={demo}
                providerTotals={providerTotals}
                selected={provider}
                onSelectProvider={setProvider}
              />

              {desktop && !demo && !report.restored && (
                <Suggestions
                  scanId={report.scanId}
                  totalBytes={report.bytes}
                  provider={provider}
                  busy={scanning ? "Wait for the scan to finish" : null}
                  onOpenProject={openProject}
                  onOpenReview={(recs) => setReviewingSuggestions(recs)}
                  onCleaned={(result) => void scan(cleanupNotice(result))}
                />
              )}

              <section class="table-section" aria-label="Projects">
                <div class="section-bar">
                  <h2>Projects</h2>
                  <span class="section-meta">
                    {provider !== "all" &&
                    !report.groups.some((item) => item.provider === provider)
                      ? "Empty"
                      : filteredGroups.length === report.groups.length
                        ? `${report.groups.length} projects · ${report.count.toLocaleString()} ${report.count === 1 ? "conversation" : "conversations"}`
                        : `Showing ${filteredGroups.length} of ${report.groups.length} projects`}
                  </span>
                </div>

                <ProjectTable
                  groups={filteredGroups}
                  totalBytes={BigInt(report.bytes)}
                  label={label}
                  sort={sort}
                  open={setGroup}
                  emptyProvider={
                    provider !== "all" &&
                    !report.groups.some((item) => item.provider === provider)
                      ? provider
                      : undefined
                  }
                  filters={[
                    ...(provider !== "all" ? [providerNames[provider]] : []),
                    ...(search.trim() ? [`“${search.trim()}”`] : []),
                  ]}
                  clear={
                    search || provider !== "all"
                      ? () => {
                          setSearch("");
                          setProvider("all");
                        }
                      : undefined
                  }
                />
              </section>

              {report.partial && <CoverageList sources={report.sources} />}
            </div>
          ) : (
            <section class="empty-workspace">
              <div class="empty-workspace-inner">
                <h1>
                  {scanning
                    ? "Scanning local storage…"
                    : desktop && !canScan
                      ? `Scanning is not supported on ${platformNames[platform]}`
                      : "No storage snapshot yet"}
                </h1>
                <p>
                  {scanning
                    ? progress
                      ? `Checking ${providerNames[progress.provider]} (${progress.count.toLocaleString()} filesystem entries checked). Results will appear automatically when complete.`
                      : "Initializing read-only scan across enabled sources."
                    : desktop && !canScan
                      ? "Scanning runs on macOS, Windows, and Linux. Explore the interface with sample data."
                      : "Run a read-only scan of Codex, Antigravity App, and Claude Code storage to inspect disk usage by project and conversation."}
                </p>
                {scanning ? (
                  <div class="indeterminate-track" aria-hidden="true">
                    <span class="indeterminate-bar" />
                  </div>
                ) : (
                  <div class="empty-actions">
                    {canScan && (
                      <button
                        class="tb-btn primary"
                        onClick={() => void scan()}
                      >
                        <RefreshCw size={13} aria-hidden="true" />
                        <span>Scan now</span>
                      </button>
                    )}
                    <button
                      class={canScan ? "tb-btn" : "tb-btn primary"}
                      onClick={() => {
                        setDemo(true);
                        setGroup(null);
                      }}
                    >
                      <span>View sample data</span>
                      <ChevronRight size={13} aria-hidden="true" />
                    </button>
                    <button
                      class="link-btn"
                      onClick={() => setView("settings")}
                    >
                      Configure sources
                    </button>
                  </div>
                )}
              </div>
            </section>
          )}
        </div>

        <footer class="statusbar" aria-label="Workspace status">
          <span class="statusbar-group">
            {scanning
              ? progress
                ? `Scanning ${providerNames[progress.provider]} · ${progress.count.toLocaleString()} filesystem entries checked`
                : "Starting scan…"
              : report
                ? `${report.groups.length.toLocaleString()} projects · ${report.count.toLocaleString()} conversations · ${formatSize(report.bytes)}`
                : "Ready to scan"}
          </span>
          <span class="statusbar-group">
            {demo
              ? "Synthetic inventory"
              : report
                ? scannedLabel(report)
                : "Local · Read-only scans"}
          </span>
        </footer>
        {ruleDialog && snapshot && (
          <RetentionDialog
            provider={ruleDialog.provider}
            project={ruleDialog.project}
            scanId={snapshot.scanId}
            onClose={() => setRuleDialog(null)}
            onDone={(result) => {
              setRuleDialog(null);
              void scan(cleanupNotice(result));
            }}
          />
        )}
      </main>
    </div>
  );
}

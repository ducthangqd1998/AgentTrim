import { useEffect, useRef, useState } from "preact/hooks";
import {
  ArrowDown,
  ArrowLeft,
  ArrowUpRight,
  BarChart3,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  CircleAlert,
  Copy,
  FolderOpen,
  HardDrive,
  Layers3,
  Monitor,
  Moon,
  RefreshCw,
  Search,
  Settings2,
  ShieldCheck,
  Sun,
  X,
} from "lucide-preact";
import codexIcon from "./assets/codex.svg";
import antigravityIcon from "./assets/antigravity.svg";
import {
  cancelScan,
  compareGroups,
  defaults,
  desktop,
  formatDate,
  formatSize,
  getSettings,
  getSnapshot,
  groupName,
  listEntries,
  pickSource,
  providerNames,
  sample,
  samplePage,
  saveSettings,
  startScan,
} from "./inventory";
import type {
  Appearance,
  Coverage,
  Group,
  Page,
  Progress,
  Provider,
  Settings,
  Snapshot,
  Sort,
  Source,
  Theme,
} from "./inventory";

const issues: Record<string, string> = {
  missingPath: "Folder missing or changed",
  permissionDenied: "Permission denied",
  skippedLinkOrMount: "Link or mount skipped",
  unsafeOrUnsupportedRoot: "Unsafe root or unsupported Linux kernel",
  unsupportedLayout: "Storage layout was not recognized",
  unsupportedPlatform: "Storage scanner is available on Linux",
  skippedSpecialFile: "Special file skipped",
  depthLimit: "Directory depth limit reached",
  entryLimit: "Scan entry limit reached",
  ioError: "Filesystem error",
};

const themeOptions = [
  { id: "system", label: "System", icon: Monitor },
  { id: "light", label: "Light", icon: Sun },
  { id: "dark", label: "Dark", icon: Moon },
] as const;

const SERIES_COUNT = 6;

const providerIcons: Record<Provider, string> = {
  codex: codexIcon,
  antigravity: antigravityIcon,
};

function ProviderIcon({
  provider,
  size = 15,
}: {
  provider: Provider;
  size?: number;
}) {
  return (
    <img
      src={providerIcons[provider]}
      alt=""
      width={size}
      height={size}
      class="provider-icon"
      aria-hidden="true"
    />
  );
}

type SelectOption<T extends string> = {
  value: T;
  label: string;
  provider?: Provider;
};

function Dropdown<T extends string>({
  label,
  value,
  options,
  onChange,
  align = "left",
}: {
  label: string;
  value: T;
  options: readonly SelectOption<T>[];
  onChange: (value: T) => void;
  align?: "left" | "right";
}) {
  const [open, setOpen] = useState(false);
  const [activeIndex, setActiveIndex] = useState(() =>
    Math.max(
      0,
      options.findIndex((opt) => opt.value === value),
    ),
  );
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const selected = options.find((opt) => opt.value === value) ?? options[0];

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: MouseEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
        triggerRef.current?.focus();
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  function openMenu() {
    const idx = options.findIndex((opt) => opt.value === value);
    setActiveIndex(idx >= 0 ? idx : 0);
    setOpen(true);
  }

  function selectOption(opt: SelectOption<T>) {
    onChange(opt.value);
    setOpen(false);
    triggerRef.current?.focus();
  }

  function onTriggerKeyDown(event: KeyboardEvent) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) {
        openMenu();
      } else {
        setActiveIndex((prev) =>
          event.key === "ArrowDown"
            ? (prev + 1) % options.length
            : (prev - 1 + options.length) % options.length,
        );
      }
    } else if (event.key === "Home" && open) {
      event.preventDefault();
      setActiveIndex(0);
    } else if (event.key === "End" && open) {
      event.preventDefault();
      setActiveIndex(options.length - 1);
    } else if ((event.key === "Enter" || event.key === " ") && open) {
      event.preventDefault();
      const opt = options[activeIndex];
      if (opt) selectOption(opt);
    } else if (event.key === "Tab" && open) {
      setOpen(false);
    }
  }

  return (
    <div class="dropdown" ref={rootRef}>
      <button
        ref={triggerRef}
        type="button"
        class="dropdown-trigger"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={label}
        onClick={() => (open ? setOpen(false) : openMenu())}
        onKeyDown={onTriggerKeyDown}
      >
        {selected.provider && (
          <ProviderIcon provider={selected.provider} size={14} />
        )}
        <span class="dropdown-value">{selected.label}</span>
        <span class="dropdown-chevron-cap" aria-hidden="true">
          <ChevronsUpDown size={11} strokeWidth={2.2} />
        </span>
      </button>
      {open && (
        <ul
          class={`dropdown-menu ${align === "right" ? "align-right" : ""}`}
          role="listbox"
          aria-label={label}
        >
          {options.map((opt, idx) => {
            const isSelected = opt.value === value;
            const isActive = idx === activeIndex;
            return (
              <li
                key={opt.value}
                role="option"
                aria-selected={isSelected}
                class={`dropdown-option ${isActive ? "active" : ""} ${isSelected ? "selected" : ""}`}
                onMouseEnter={() => setActiveIndex(idx)}
                onMouseDown={(event) => {
                  event.preventDefault();
                  selectOption(opt);
                }}
              >
                <span class="dropdown-check" aria-hidden="true">
                  {isSelected && <Check size={13} strokeWidth={2.5} />}
                </span>
                {opt.provider && (
                  <ProviderIcon provider={opt.provider} size={15} />
                )}
                <span class="dropdown-option-label">{opt.label}</span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

const providerFilterOptions: readonly SelectOption<Provider | "all">[] = [
  { value: "all", label: "All providers" },
  { value: "codex", label: "Codex", provider: "codex" },
  { value: "antigravity", label: "Antigravity App", provider: "antigravity" },
];

const sortOptions: readonly SelectOption<Sort>[] = [
  { value: "size", label: "Largest first" },
  { value: "modified", label: "Recently modified" },
];

function groupKey(g: Group) {
  return `${g.provider}:${g.project ?? ""}`;
}

export function App() {
  const [view, setView] = useState<"projects" | "settings">("projects");
  const [settings, setSettings] = useState<Settings>(defaults);
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [demo, setDemo] = useState(!desktop);
  const [group, setGroup] = useState<Group | null>(null);
  const [provider, setProvider] = useState<Provider | "all">("all");
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<Sort>("size");
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(
    null,
  );
  const [dismissedPartialId, setDismissedPartialId] = useState<number | null>(
    null,
  );
  const [sourcesOpen, setSourcesOpen] = useState(true);
  const [projectsOpen, setProjectsOpen] = useState(true);
  const [failure, setFailure] = useState<Coverage[]>([]);
  const [scanning, setScanning] = useState(false);
  const [savingAppearance, setSavingAppearance] = useState(false);
  const [progress, setProgress] = useState<Extract<
    Progress,
    { type: "observed" }
  > | null>(null);
  const activeScan = useRef<number | null>(null);
  const scanButton = useRef<HTMLButtonElement>(null);
  const detailHeading = useRef<HTMLHeadingElement>(null);
  const report = demo ? sample : snapshot;
  const stale =
    !demo && report && report.scopeRevision !== settings.scopeRevision;

  useEffect(() => {
    if (!desktop) return;
    void getSettings()
      .then(setSettings)
      .catch((error) => setNotice({ text: String(error), error: true }));
    void getSnapshot()
      .then(setSnapshot)
      .catch((error) => setNotice({ text: String(error), error: true }));
  }, []);

  useEffect(() => {
    document.documentElement.dataset.theme = settings.appearance.theme;
    document.documentElement.dataset.transparency = settings.appearance
      .transparency
      ? "on"
      : "off";
  }, [settings.appearance]);

  useEffect(() => {
    if (group) detailHeading.current?.focus();
  }, [group]);

  async function scan() {
    setDemo(false);
    setGroup(null);
    setFailure([]);
    setNotice(null);
    setScanning(true);
    setProgress(null);
    activeScan.current = null;
    let finished = false;
    try {
      const id = await startScan((message) => {
        if (
          finished ||
          (activeScan.current !== null && activeScan.current !== message.scanId)
        )
          return;
        activeScan.current = message.scanId;
        if (message.type === "observed") {
          setProgress(message);
          return;
        }
        finished = true;
        activeScan.current = null;
        setScanning(false);
        setProgress(null);
        if (message.outcome === "complete" || message.outcome === "partial") {
          void getSnapshot()
            .then((next) => {
              setSnapshot((old) =>
                old && next && old.scanId > next.scanId ? old : next,
              );
              setGroup(null);
            })
            .catch((error) => setNotice({ text: String(error), error: true }));
        } else {
          setFailure(message.sources);
          const cancelled = message.outcome === "cancelled";
          const text = cancelled
            ? "Scan cancelled. Previous results are unchanged."
            : message.outcome === "settingsChanged"
              ? "Scan scope changed. Start another scan to refresh results."
              : "No enabled source could be scanned. Review your source folders.";
          setNotice({ text, error: !cancelled });
          if (cancelled)
            requestAnimationFrame(() => scanButton.current?.focus());
        }
      });
      if (!finished) activeScan.current = id;
    } catch (error) {
      setScanning(false);
      setNotice({ text: String(error), error: true });
    }
  }

  async function cancel() {
    if (activeScan.current === null) return;
    try {
      await cancelScan(activeScan.current);
    } catch (error) {
      setNotice({ text: String(error), error: true });
    }
  }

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

  const colorIndexByKey = new Map<string, number>();
  sortedBySize.forEach((item, index) => {
    colorIndexByKey.set(groupKey(item), index % SERIES_COUNT);
  });

  const providerTotals = (["codex", "antigravity"] as const)
    .filter(
      (id) =>
        report &&
        (report.sources.some((source) => source.provider === id) || demo),
    )
    .map((id) => {
      const source = report?.sources.find((item) => item.provider === id);
      const matching =
        report?.groups.filter((item) => item.provider === id) ?? [];
      const total = matching.reduce((sum, item) => sum + BigInt(item.bytes), 0n);
      const conversations = matching.reduce((sum, item) => sum + item.count, 0);
      const fraction =
        !report || BigInt(report.bytes) === 0n
          ? 0
          : Number((total * 1000n) / BigInt(report.bytes)) / 10;
      return { id, source, total, conversations, fraction };
    });

  const filteredGroups = report
    ? report.groups
        .filter(
          (item) =>
            (provider === "all" || provider === item.provider) &&
            `${groupName(item.project)} ${item.project ?? ""}`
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

      <aside class="sidebar">
        <div class="sidebar-brand">
          <Layers3 size={16} strokeWidth={2} aria-hidden="true" />
          <span>AgentTrim</span>
        </div>

        <nav class="sidebar-nav" aria-label="Main navigation">
          <button
            class="nav-item"
            aria-current={
              view === "projects" && !group && provider === "all"
                ? "page"
                : undefined
            }
            onClick={() => {
              setView("projects");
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
            aria-current={view === "settings" ? "page" : undefined}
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
                  <button
                    class="tree-row"
                    aria-current={
                      view === "projects" && !group && provider === "all"
                        ? "true"
                        : undefined
                    }
                    onClick={() => {
                      setView("projects");
                      setGroup(null);
                      setProvider("all");
                    }}
                  >
                    <HardDrive size={13} aria-hidden="true" />
                    <span class="tree-name">All Storage</span>
                    <span class="tree-size">{formatSize(report.bytes)}</span>
                  </button>
                  {providerTotals.map(({ id, source, total }) => (
                    <button
                      key={id}
                      class="tree-row"
                      aria-current={
                        view === "projects" && !group && provider === id
                          ? "true"
                          : undefined
                      }
                      onClick={() => {
                        setView("projects");
                        setGroup(null);
                        setProvider(id);
                      }}
                    >
                      <ProviderIcon provider={id} size={14} />
                      <span class="tree-name">{providerNames[id]}</span>
                      <span class="tree-size">
                        {source && !source.recognized ? "—" : formatSize(total)}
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
                  sortedBySize.slice(0, 10).map((item, idx) => {
                    const key = groupKey(item);
                    const active =
                      view === "projects" && group && groupKey(group) === key;
                    return (
                      <button
                        key={key}
                        class="tree-row"
                        title={`${groupName(item.project)} (${providerNames[item.provider]})`}
                        aria-current={active ? "true" : undefined}
                        onClick={() => {
                          setView("projects");
                          setGroup(item);
                        }}
                      >
                        <ProviderIcon provider={item.provider} size={13} />
                        <span class="tree-name">{groupName(item.project)}</span>
                        <span class="tree-size">{formatSize(item.bytes)}</span>
                      </button>
                    );
                  })}
              </div>
            )}
          </div>
        )}

        <div class="sidebar-footer">
          <ShieldCheck size={13} aria-hidden="true" />
          <span>Local · Read only</span>
        </div>
      </aside>

      <main id="main" class="main" tabIndex={-1}>
        <header class="toolbar">
          <div class="toolbar-left">
            {view === "settings" ? (
              <h1 class="toolbar-title">Settings</h1>
            ) : group ? (
              <nav class="breadcrumb" aria-label="Breadcrumb">
                <button class="breadcrumb-link" onClick={() => setGroup(null)}>
                  <ArrowLeft size={13} aria-hidden="true" />
                  <span>Overview</span>
                </button>
                <ChevronRight
                  size={13}
                  class="breadcrumb-sep"
                  aria-hidden="true"
                />
                <span class="breadcrumb-current">
                  <ProviderIcon provider={group.provider} size={14} />
                  <span>{groupName(group.project)}</span>
                </span>
              </nav>
            ) : (
              <span class="toolbar-title">
                {provider === "all"
                  ? "Storage Overview"
                  : providerNames[provider]}
              </span>
            )}
            {demo && <span class="badge">Sample</span>}
          </div>

          <div class="toolbar-right">
            {view === "projects" && !group && report && (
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
                    aria-label="Find projects"
                    placeholder="Search…"
                    value={search}
                    onInput={(event) => setSearch(event.currentTarget.value)}
                  />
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
              desktop &&
              view === "projects" && (
                <button
                  ref={scanButton}
                  class="tb-btn primary"
                  onClick={() => {
                    setView("projects");
                    void scan();
                  }}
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
                ? `Scanning ${providerNames[progress.provider]} · ${progress.count.toLocaleString()} filesystem items checked`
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

        <div class={`content ${view === "settings" ? "content-settings" : ""}`}>
          {view === "settings" ? (
            <div class="settings-view">
              <section class="settings-block">
                <h2>Appearance</h2>
                <div class="settings-card">
                  <div class="setting-row">
                    <div class="setting-copy">
                      <strong>Theme</strong>
                      <p>Follow system appearance or pick an explicit theme.</p>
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
                  <label class="setting-row">
                    <span class="setting-copy">
                      <strong>Sidebar transparency</strong>
                      <span class="muted-caption">
                        Subtle translucent backdrop on sidebar and toolbar.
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
                <div class="source-list">
                  {settings.sources.map((source) => (
                    <SourceEditor
                      key={source.provider}
                      source={source}
                      onSave={setSettings}
                    />
                  ))}
                </div>
                {!desktop && (
                  <p class="muted-caption">
                    Open the desktop app to change folders or start a scan.
                  </p>
                )}
              </section>
            </div>
          ) : group && report ? (
            <ProjectDetail
              group={group}
              report={report}
              demo={demo}
              heading={detailHeading}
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
                  <button
                    class="link-btn"
                    onClick={() => setView("settings")}
                  >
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
                sortedBySize={sortedBySize}
                onSelectGroup={setGroup}
              />

              <section class="table-section" aria-label="Projects">
                <div class="section-bar">
                  <h2>Projects</h2>
                  <span class="section-meta">
                    {filteredGroups.length === report.groups.length
                      ? `${report.groups.length} projects · ${report.count.toLocaleString()} ${report.count === 1 ? "conversation" : "conversations"}`
                      : `Showing ${filteredGroups.length} of ${report.groups.length} projects`}
                  </span>
                </div>

                <ProjectTable
                  groups={filteredGroups}
                  totalBytes={BigInt(report.bytes)}
                  colorIndexByKey={colorIndexByKey}
                  open={setGroup}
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
                    : "No storage snapshot yet"}
                </h1>
                <p>
                  {scanning
                    ? progress
                      ? `Checking ${providerNames[progress.provider]} (${progress.count.toLocaleString()} items observed). Results will appear automatically when complete.`
                      : "Initializing read-only scan across enabled sources."
                    : "Run a read-only scan of Codex and Antigravity App storage to inspect disk usage by project and conversation."}
                </p>
                {scanning ? (
                  <div class="indeterminate-track" aria-hidden="true">
                    <span class="indeterminate-bar" />
                  </div>
                ) : (
                  <div class="empty-actions">
                    {desktop && (
                      <button
                        class="tb-btn primary"
                        onClick={() => void scan()}
                      >
                        <RefreshCw size={13} aria-hidden="true" />
                        <span>Scan now</span>
                      </button>
                    )}
                    <button
                      class="tb-btn"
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
                ? `Scanning ${providerNames[progress.provider]} · ${progress.count.toLocaleString()} items checked`
                : "Starting scan…"
              : report
                ? `${report.groups.length.toLocaleString()} projects · ${report.count.toLocaleString()} conversations · ${formatSize(report.bytes)}`
                : "Ready to scan"}
          </span>
          <span class="statusbar-group">
            {demo
              ? "Synthetic inventory"
              : report
                ? `Scanned ${formatDate(report.finishedAt)}`
                : "Local · Read only"}
          </span>
        </footer>
      </main>
    </div>
  );
}

function AnalyticsStrip({
  report,
  demo,
  providerTotals,
  sortedBySize,
  onSelectGroup,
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
  sortedBySize: Group[];
  onSelectGroup: (group: Group) => void;
}) {
  const totalBytes = BigInt(report.bytes);
  const largest = sortedBySize[0];
  const topSlices = sortedBySize.slice(0, 5);
  const restBytes = sortedBySize
    .slice(5)
    .reduce((sum, item) => sum + BigInt(item.bytes), 0n);

  const slices: {
    key: string;
    label: string;
    bytes: bigint;
    fraction: number;
    series: number;
    group?: Group;
  }[] = topSlices.map((item, index) => ({
    key: groupKey(item),
    label: groupName(item.project),
    bytes: BigInt(item.bytes),
    fraction:
      totalBytes === 0n
        ? 0
        : Number((BigInt(item.bytes) * 1000n) / totalBytes) / 10,
    series: index % SERIES_COUNT,
    group: item,
  }));

  if (restBytes > 0n) {
    slices.push({
      key: "other",
      label: "Other projects",
      bytes: restBytes,
      fraction:
        totalBytes === 0n
          ? 0
          : Number((restBytes * 1000n) / totalBytes) / 10,
      series: 5,
    });
  }

  const radius = 44;
  const circumference = 2 * Math.PI * radius;
  let offset = 0;

  return (
    <section class="analytics-strip" aria-label="Storage summary">
      <div class="metric-card">
        <div class="col-title">Total logical size</div>
        <div class="kpi-value">{formatSize(report.bytes)}</div>
        <div class="kpi-sub">
          {demo
            ? "Synthetic inventory"
            : `Scanned ${formatDate(report.finishedAt)}`}
        </div>
        <dl class="stat-list">
          <div>
            <dt>Projects</dt>
            <dd>{report.groups.length.toLocaleString()}</dd>
          </div>
          <div>
            <dt>Conversations</dt>
            <dd>{report.count.toLocaleString()}</dd>
          </div>
          {largest && (
            <div>
              <dt>Largest</dt>
              <dd class="stat-truncate" title={groupName(largest.project)}>
                {groupName(largest.project)} ({formatSize(largest.bytes)})
              </dd>
            </div>
          )}
        </dl>
      </div>

      <div class="chart-card">
        <div class="col-title">Storage by project</div>
        <div class="donut-layout">
          <div class="donut-wrap">
            <svg
              viewBox="0 0 116 116"
              width="112"
              height="112"
              class="donut-svg"
              aria-hidden="true"
            >
              <circle
                cx="58"
                cy="58"
                r={radius}
                fill="none"
                stroke="var(--track)"
                stroke-width="18"
              />
              {slices.map((slice) => {
                const dash = (slice.fraction / 100) * circumference;
                const currentOffset = offset;
                offset += dash;
                return (
                  <circle
                    key={slice.key}
                    cx="58"
                    cy="58"
                    r={radius}
                    fill="none"
                    class={`donut-slice series-stroke-${slice.series}`}
                    stroke-width="18"
                    stroke-dasharray={`${Math.max(dash - 1.5, 0)} ${circumference}`}
                    stroke-dashoffset={-currentOffset}
                    transform="rotate(-90 58 58)"
                  />
                );
              })}
            </svg>
            <div class="donut-center" aria-hidden="true">
              <strong>{report.groups.length}</strong>
              <span>{report.groups.length === 1 ? "project" : "projects"}</span>
            </div>
          </div>

          <ul class="donut-legend">
            {slices.map((slice) => (
              <li key={slice.key}>
                {slice.group ? (
                  <button
                    class="legend-btn"
                    onClick={() => onSelectGroup(slice.group!)}
                  >
                    <span
                      class={`dot series-${slice.series}`}
                      aria-hidden="true"
                    />
                    <span class="legend-name">{slice.label}</span>
                    <span class="legend-pct">{Math.round(slice.fraction)}%</span>
                    <span class="legend-val">{formatSize(slice.bytes)}</span>
                  </button>
                ) : (
                  <div class="legend-row">
                    <span
                      class={`dot series-${slice.series}`}
                      aria-hidden="true"
                    />
                    <span class="legend-name">{slice.label}</span>
                    <span class="legend-pct">{Math.round(slice.fraction)}%</span>
                    <span class="legend-val">{formatSize(slice.bytes)}</span>
                  </div>
                )}
              </li>
            ))}
          </ul>

          <table class="sr-only">
            <caption>Storage share by project</caption>
            <thead>
              <tr>
                <th>Project</th>
                <th>Size</th>
                <th>Share</th>
              </tr>
            </thead>
            <tbody>
              {slices.map((slice) => (
                <tr key={slice.key}>
                  <td>{slice.label}</td>
                  <td>{formatSize(slice.bytes)}</td>
                  <td>{Math.round(slice.fraction)}%</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>

      <div class="provider-card-box">
        <div class="col-title">By provider</div>
        <div class="provider-bars">
          {providerTotals.map(({ id, source, total, conversations, fraction }) => (
            <div class={`provider-row ${id}`} key={id}>
              <div class="provider-row-head">
                <ProviderIcon provider={id} size={15} />
                <span class="provider-row-name">{providerNames[id]}</span>
                <span class="provider-row-pct">
                  {source && !source.recognized
                    ? "Unavailable"
                    : `${Math.round(fraction)}%`}
                </span>
                <strong class="provider-row-val">
                  {source && !source.recognized ? "—" : formatSize(total)}
                </strong>
              </div>
              {(source?.recognized || demo) && (
                <div class="bar-track" aria-hidden="true">
                  <span
                    class={`bar-fill ${id}`}
                    style={{ width: `${Math.max(fraction, fraction > 0 ? 2 : 0)}%` }}
                  />
                </div>
              )}
              <div class="provider-row-meta">
                <span>
                  {conversations.toLocaleString()}{" "}
                  {conversations === 1 ? "conversation" : "conversations"}
                </span>
                {id === "antigravity" && !demo && (
                  <span>
                    <code>brain/</code> only
                  </span>
                )}
              </div>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}

function CoverageList({ sources }: { sources: Coverage[] }) {
  const rows = sources.flatMap((source) =>
    Object.entries(source.issues)
      .filter(([key]) => key in issues)
      .map(([key, count]) => ({ provider: source.provider, key, count })),
  );
  if (!rows.length) return null;
  return (
    <ul class="coverage" aria-label="Scan coverage issues">
      {rows.map(({ provider, key, count }) => (
        <li key={`${provider}:${key}`}>
          <strong>{providerNames[provider]}</strong> · {issues[key]}{" "}
          {count > 1 ? `(${count})` : ""}
        </li>
      ))}
    </ul>
  );
}

function ProjectTable({
  groups,
  totalBytes,
  colorIndexByKey,
  open,
  clear,
}: {
  groups: Group[];
  totalBytes: bigint;
  colorIndexByKey: Map<string, number>;
  open: (group: Group) => void;
  clear?: () => void;
}) {
  if (!groups.length)
    return (
      <div class="empty-list">
        <FolderOpen size={20} aria-hidden="true" />
        <p>
          {clear
            ? "No projects match the current filters."
            : "No conversations found in the scanned storage."}
        </p>
        {clear && (
          <button class="tb-btn" onClick={clear}>
            Clear filters
          </button>
        )}
      </div>
    );

  return (
    <div class="project-table" role="table" aria-label="Projects">
      <div class="table-columns" role="row">
        <span role="columnheader">Project</span>
        <span role="columnheader">Provider</span>
        <span role="columnheader" class="col-num">
          Items
        </span>
        <span role="columnheader" class="col-num">
          Share
        </span>
        <span role="columnheader" class="col-num col-size-head">
          Size <ArrowDown size={11} aria-hidden="true" />
        </span>
      </div>
      {groups.map((item) => {
        const key = groupKey(item);
        const seriesIdx = colorIndexByKey.get(key) ?? 0;
        const pct =
          totalBytes === 0n
            ? 0
            : Number((BigInt(item.bytes) * 1000n) / totalBytes) / 10;
        return (
          <div class="table-row" role="row" key={key}>
            <span class="project-cell" role="cell">
              <span
                class={`dot series-${seriesIdx}`}
                aria-hidden="true"
              />
              <span class="project-label">
                <button class="project-link" onClick={() => open(item)}>
                  {groupName(item.project)}
                </button>
                <small title={item.project ?? undefined}>
                  {item.project ?? "Unassigned · project path unavailable"}
                </small>
              </span>
            </span>
            <span role="cell" class="provider-cell">
              <ProviderIcon provider={item.provider} size={15} />
              <span>{providerNames[item.provider]}</span>
            </span>
            <span role="cell" class="num count-cell">
              {item.count.toLocaleString()}
              <span class="count-unit">
                {" "}
                {item.count === 1 ? "item" : "items"}
              </span>
            </span>
            <span role="cell" class="share-cell">
              <span class="mini-track" aria-hidden="true">
                <span
                  class={`mini-fill series-bg-${seriesIdx}`}
                  style={{ width: `${Math.max(pct, pct > 0 ? 3 : 0)}%` }}
                />
              </span>
              <span class="share-pct num">
                {pct < 1 && pct > 0 ? "<1%" : `${Math.round(pct)}%`}
              </span>
            </span>
            <span role="cell" class="num size-cell">
              <span>{formatSize(item.bytes)}</span>
              <ChevronRight size={13} aria-hidden="true" />
            </span>
          </div>
        );
      })}
    </div>
  );
}

function ProjectDetail({
  group,
  report,
  demo,
  heading,
}: {
  group: Group;
  report: Snapshot;
  demo: boolean;
  heading: { current: HTMLHeadingElement | null };
}) {
  const [sort, setSort] = useState<Sort>("size");
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<Page | null>(null);
  const [error, setError] = useState("");
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
  const groupBytes = BigInt(group.bytes);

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
            {groupName(group.project)}
          </h1>
          {group.project ? (
            <code class="detail-path">{group.project}</code>
          ) : (
            <span class="detail-path-empty">
              Project path unavailable for this group
            </span>
          )}
        </div>
        <div class="detail-stats">
          <div class="detail-stat">
            <span class="detail-stat-label">Provider</span>
            <span class="detail-stat-val">
              <ProviderIcon provider={group.provider} size={14} />
              <span>{providerNames[group.provider]}</span>
            </span>
          </div>
          <div class="detail-stat">
            <span class="detail-stat-label">Conversations</span>
            <span class="detail-stat-val num">
              {group.count.toLocaleString()}
            </span>
          </div>
          <div class="detail-stat">
            <span class="detail-stat-label">Logical size</span>
            <span class="detail-stat-val detail-stat-accent num">
              {formatSize(group.bytes)}
            </span>
          </div>
        </div>
      </div>

      <div class="detail-list-bar">
        <h2>Conversations</h2>
        <div class="detail-list-controls">
          {page && (
            <span class="section-meta">
              {page.entries.length > 0
                ? `${offset + 1}–${offset + page.entries.length} of ${page.total.toLocaleString()}`
                : "0 items"}
            </span>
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
        </div>
      </div>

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
          <div class="entries-header" aria-hidden="true">
            <span>Conversation</span>
            <span>Modified</span>
            <span class="col-num">Share</span>
            <span class="col-num col-size-head">
              Size <ArrowDown size={11} />
            </span>
          </div>
          <ul class="entries">
            {page.entries.map((entry) => {
              const pct =
                groupBytes === 0n
                  ? 0
                  : Number((BigInt(entry.bytes) * 1000n) / groupBytes) / 10;
              return (
                <li key={`${entry.conversationId}:${entry.paths[0]}`}>
                  <details class="entry-details">
                    <summary class="entry-row">
                      <span class="entry-id-cell">
                        <ChevronRight
                          size={14}
                          class="entry-chevron"
                          aria-hidden="true"
                        />
                        <code class="entry-id" title={entry.conversationId}>
                          {entry.conversationId}
                        </code>
                        {entry.archived && (
                          <span class="entry-tag">Archived</span>
                        )}
                        {entry.mapping === "compressed" && (
                          <span class="entry-tag entry-tag-muted">.zst</span>
                        )}
                      </span>
                      <span class="entry-date num">
                        {formatDate(entry.modifiedAt)}
                      </span>
                      <span class="entry-share">
                        <span class="mini-track" aria-hidden="true">
                          <span
                            class={`mini-fill ${entry.provider}`}
                            style={{
                              width: `${Math.max(pct, pct > 0 ? 4 : 0)}%`,
                            }}
                          />
                        </span>
                        <span class="share-pct num">
                          {pct < 1 && pct > 0 ? "<1%" : `${Math.round(pct)}%`}
                        </span>
                      </span>
                      <strong class="entry-size num">
                        {formatSize(entry.bytes)}
                      </strong>
                    </summary>
                    <div class="entry-paths">
                      <div class="entry-paths-card">
                        <div class="entry-paths-label">
                          {entry.paths.length > 1
                            ? `Storage paths (${entry.paths.length})`
                            : "Storage path"}
                        </div>
                        {entry.paths.map((path) => (
                          <div class="entry-path-row" key={path}>
                            <code>{path}</code>
                            <button
                              type="button"
                              class="copy-btn"
                              aria-label={`Copy path ${path}`}
                              onClick={() => copyPath(path)}
                            >
                              {copiedPath === path ? (
                                <>
                                  <Check size={12} aria-hidden="true" />
                                  <span>Copied</span>
                                </>
                              ) : (
                                <>
                                  <Copy size={12} aria-hidden="true" />
                                  <span>Copy</span>
                                </>
                              )}
                            </button>
                          </div>
                        ))}
                        {entry.mapping !== "recorded" && (
                          <p class="entry-note">
                            <CircleAlert size={12} aria-hidden="true" />
                            <span>
                              {entry.mapping === "compressed"
                                ? "Compressed rollout header was not opened."
                                : entry.mapping === "providerUnverified"
                                  ? "Project mapping is not verified for this provider."
                                  : "Project metadata is unavailable."}
                            </span>
                          </p>
                        )}
                      </div>
                    </div>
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

function SourceEditor({
  source,
  onSave,
}: {
  source: Source;
  onSave: (settings: Settings) => void;
}) {
  const savedExclusions = source.exclusions.join("\n");
  const [candidate, setCandidate] = useState<{
    path: string;
    id: number;
  } | null>(null);
  const [enabled, setEnabled] = useState(source.enabled);
  const [exclusions, setExclusions] = useState(source.exclusions.join("\n"));
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{
    text: string;
    error: boolean;
  } | null>(null);
  useEffect(() => {
    setEnabled(source.enabled);
    setExclusions(savedExclusions);
  }, [source.enabled, savedExclusions]);

  async function choose() {
    setBusy(true);
    try {
      const picked = await pickSource(source.provider);
      if (picked) setCandidate(picked);
    } catch (error) {
      setFeedback({ text: String(error), error: true });
    } finally {
      setBusy(false);
    }
  }

  async function save() {
    setBusy(true);
    try {
      onSave(
        await saveSettings(
          {
            provider: source.provider,
            candidateId: candidate?.id,
            enabled,
            exclusions: exclusions
              .split("\n")
              .map((path) => path.trim())
              .filter(Boolean),
          },
          null,
        ),
      );
      setCandidate(null);
      setFeedback({ text: "Saved.", error: false });
    } catch (error) {
      setFeedback({ text: String(error), error: true });
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="settings-card source-editor">
      <div class="setting-row">
        <div class="setting-copy">
          <h3>
            <ProviderIcon provider={source.provider} size={17} />
            <span>{providerNames[source.provider]}</span>
          </h3>
          <code class="path">{candidate?.path ?? source.root}</code>
        </div>
        <button
          class="pill-btn"
          disabled={!desktop || busy}
          onClick={() => void choose()}
        >
          <FolderOpen size={13} aria-hidden="true" />
          <span>Change folder</span>
        </button>
      </div>
      <label class="setting-row">
        <span class="setting-copy">
          <strong>Include in scan</strong>
          <span class="muted-caption">
            Scan this storage directory during local inspections.
          </span>
        </span>
        <input
          type="checkbox"
          class="switch"
          checked={enabled}
          disabled={!desktop || busy}
          onChange={(event) => setEnabled(event.currentTarget.checked)}
        />
      </label>
      <div class="setting-row setting-row-stack">
        <label class="exclusions">
          <strong>Relative exclusions</strong>
          <small>One path relative to the source folder per line.</small>
          <textarea
            placeholder={
              source.provider === "codex" ? "archived_sessions" : "brain/example"
            }
            rows={2}
            disabled={!desktop || busy}
            value={exclusions}
            onInput={(event) => setExclusions(event.currentTarget.value)}
          />
        </label>
      </div>
      <div class="source-footer">
        <div class="source-feedback">
          {feedback && (
            <span
              class={feedback.error ? "feedback-error" : "feedback-ok"}
              role={feedback.error ? "alert" : "status"}
            >
              {feedback.text}
            </span>
          )}
        </div>
        <button
          class="pill-btn"
          disabled={!desktop || busy}
          onClick={() => void save()}
        >
          Save source
        </button>
      </div>
    </div>
  );
}

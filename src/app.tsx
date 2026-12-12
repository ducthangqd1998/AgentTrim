import { useEffect, useId, useRef, useState } from "preact/hooks";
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
  Monitor,
  Moon,
  Pin,
  RefreshCw,
  Search,
  Settings2,
  Sun,
  Trash2,
  X,
} from "lucide-preact";
import codexIcon from "./assets/codex.svg";
import antigravityIcon from "./assets/antigravity.svg";
import claudeIcon from "./assets/claude.svg";
import logoIcon from "./assets/logo.png";
import {
  cancelScan,
  compareGroups,
  defaults,
  emptyPolicy,
  KEEP_NEWEST,
  canScan,
  desktop,
  modAria,
  modKey,
  platform,
  platformNames,
  formatDate,
  formatSize,
  getSettings,
  getSnapshot,
  groupLabels,
  shortPath,
  listEntries,
  listenCleanupProgress,
  pickSource,
  planCleanup,
  planRetention,
  providerNames,
  providers,
  runCleanup,
  runAutoCleanup,
  reviewRetention,
  runRetention,
  sample,
  samplePage,
  saveAutomation,
  saveProjectRule,
  saveRetention,
  saveSettings,
  startScan,
} from "./inventory";
import type {
  Accent,
  Appearance,
  AutoReport,
  Automation,
  Schedule,
  CleanupPlan,
  CleanupProgress,
  CleanupReport,
  CleanupSelection,
  Coverage,
  Group,
  Labeler,
  Page,
  Policy,
  ProjectRule,
  Progress,
  Provider,
  RetentionPlan,
  Settings,
  Snapshot,
  Sort,
  Source,
  Theme,
} from "./inventory";

const issues: Record<string, string> = {
  missingPath: "Folder missing or changed",
  permissionDenied: "Permission denied",
  unsafeOrUnsupportedRoot: "Folder path is not supported",
  unsupportedLayout: "Storage layout was not recognized",
  unsupportedPlatform: "Scanning is not supported on this OS",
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

const accentOptions: readonly SelectOption<Accent>[] = [
  { value: "blue", label: "Blue", swatch: "#3186ff" },
  { value: "sky", label: "Sky", swatch: "#0ea5e9" },
  { value: "emerald", label: "Mint", swatch: "#00b95c" },
  { value: "amber", label: "Solar", swatch: "#ff8a00" },
  { value: "coral", label: "Coral", swatch: "#fc413d" },
  { value: "graphite", label: "Carbon", swatch: "#1c1f26" },
];

const validAccents = new Set<string>(
  accentOptions.map((option) => option.value),
);

function normalizeAccent(value: unknown): Accent {
  if (value === "teal") return "sky";
  if (value === "rose") return "coral";
  return typeof value === "string" && validAccents.has(value)
    ? (value as Accent)
    : "blue";
}


const providerIcons: Record<Provider, string> = {
  codex: codexIcon,
  antigravity: antigravityIcon,
  claude: claudeIcon,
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
  swatch?: string;
};

function Dropdown<T extends string>({
  label,
  value,
  options,
  onChange,
  align = "left",
  disabled = false,
}: {
  label: string;
  value: T;
  options: readonly SelectOption<T>[];
  onChange: (value: T) => void;
  align?: "left" | "right";
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [dropUp, setDropUp] = useState(false);
  const [activeIndex, setActiveIndex] = useState(() =>
    Math.max(
      0,
      options.findIndex((opt) => opt.value === value),
    ),
  );
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listId = useId();
  const optionId = (idx: number) => `${listId}-option-${idx}`;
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
    const rect = triggerRef.current?.getBoundingClientRect();
    if (rect) {
      const spaceBelow = window.innerHeight - rect.bottom - 36;
      const estimatedHeight = Math.min(options.length * 28 + 16, 260);
      setDropUp(spaceBelow < estimatedHeight && rect.top > spaceBelow);
    } else {
      setDropUp(false);
    }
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
        aria-controls={listId}
        aria-activedescendant={open ? optionId(activeIndex) : undefined}
        aria-label={label}
        disabled={disabled}
        onClick={() => (open ? setOpen(false) : openMenu())}
        onKeyDown={onTriggerKeyDown}
      >
        {selected.provider && (
          <ProviderIcon provider={selected.provider} size={14} />
        )}
        {selected.swatch && (
          <span
            class="dropdown-swatch"
            style={{ backgroundColor: selected.swatch }}
            aria-hidden="true"
          />
        )}
        <span class="dropdown-value">{selected.label}</span>
        <span class="dropdown-chevron-cap" aria-hidden="true">
          <ChevronsUpDown size={11} strokeWidth={2.2} />
        </span>
      </button>
      {open && (
        <ul
          id={listId}
          class={`dropdown-menu${align === "right" ? " align-right" : ""}${dropUp ? " drop-up" : ""}`}
          role="listbox"
          aria-label={label}
        >
          {options.map((opt, idx) => {
            const isSelected = opt.value === value;
            const isActive = idx === activeIndex;
            return (
              <li
                key={opt.value}
                id={optionId(idx)}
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
                {opt.swatch && (
                  <span
                    class="dropdown-swatch"
                    style={{ backgroundColor: opt.swatch }}
                    aria-hidden="true"
                  />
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
  { value: "claude", label: "Claude Code", provider: "claude" },
];

const sortOptions: readonly SelectOption<Sort>[] = [
  { value: "size", label: "Largest first" },
  { value: "modified", label: "Recently modified" },
];

/** Seconds after which returning to the window refreshes results. */
const REFRESH_AFTER = 15 * 60;

/** When a snapshot was taken, and whether it is from an earlier session. */
const scannedLabel = (report: Snapshot) =>
  `${report.restored ? "Last scanned" : "Scanned"} ${formatDate(report.finishedAt)}`;

function groupKey(g: Group) {
  return `${g.provider}:${g.project ?? ""}`;
}

// With the macOS overlay title bar, the chrome itself must move the window.
const dragRegion =
  desktop && platform === "macos" ? { "data-tauri-drag-region": true } : {};

const appearanceKey = "agenttrim.appearance";

/** The appearance cached from the last session, so the first frame uses the chosen theme. */
export function savedAppearance(): Appearance | null {
  try {
    const saved = JSON.parse(localStorage.getItem(appearanceKey) ?? "null");
    if (
      !saved ||
      !["system", "light", "dark"].includes(saved.theme) ||
      typeof saved.transparency !== "boolean"
    ) {
      return null;
    }
    const accent = normalizeAccent(saved.accent);
    return { theme: saved.theme, transparency: saved.transparency, accent };
  } catch {
    return null;
  }
}

export function applyAppearance({ theme, transparency, accent }: Appearance) {
  document.documentElement.dataset.theme = theme;
  document.documentElement.dataset.transparency = transparency ? "on" : "off";
  document.documentElement.dataset.accent = normalizeAccent(accent);
}

export function App() {
  const [view, setView] = useState<"projects" | "settings">("projects");
  const [settings, setSettings] = useState<Settings>(() => ({
    ...defaults,
    appearance: savedAppearance() ?? defaults.appearance,
  }));
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [demo, setDemo] = useState(!desktop);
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
      setGroup(null);
      requestAnimationFrame(() => searchInput.current?.focus());
    } else if (key === ",") {
      event.preventDefault();
      setView("settings");
    } else if (key === "[" && view === "projects" && group) {
      event.preventDefault();
      setGroup(null);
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
      getSnapshot().then((next) => {
        setSnapshot(next);
        return next;
      }),
    ])
      .then(([next]) => {
        if (next.scanOnOpen && !next.readWarning && canScan)
          void scanNow.current(null, true);
      })
      .catch((error) => setNotice({ text: String(error), error: true }))
      .finally(() => (launched.current = true));
  }, []);

  // Coming back to the window after a while refreshes results, as opening it does.
  const launched = useRef(false);
  const refreshOnFocus = useRef(() => {});
  refreshOnFocus.current = () => {
    // The window gains focus as it opens; the launch scan covers that.
    if (!launched.current || !canScan || demo || scanning || !settings.scanOnOpen || settings.readWarning)
      return;
    if (snapshot && Date.now() / 1000 - snapshot.finishedAt < REFRESH_AFTER) return;
    void scan(null, true);
  };
  useEffect(() => {
    if (!desktop) return;
    const onFocus = () => refreshOnFocus.current();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  // Scheduled cleanup: ask on launch and every 15 minutes. The backend decides whether a run
  // is due, so this only reports what happened.
  const autoTick = useRef<() => Promise<void>>(async () => {});
  // A tick during a scan, such as the launch scan, runs when the scan ends.
  const autoPending = useRef(false);
  autoTick.current = async () => {
    if (scanning) {
      autoPending.current = true;
      return;
    }
    try {
      const result = await runAutoCleanup();
      if (!result) return;
      setSettings(await getSettings());
      const message = autoNotice(result);
      if (result.deleted > 0 || result.failed > 0) void scan(message);
      else if (result.skipped.length) setNotice(message);
    } catch (error) {
      setNotice({ text: `Automatic cleanup: ${String(error)}`, error: true });
    }
  };
  useEffect(() => {
    if (!desktop || !canScan) return;
    const first = setTimeout(() => void autoTick.current(), 3000);
    const every = setInterval(() => void autoTick.current(), 15 * 60 * 1000);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, []);

  useEffect(() => applyAppearance(settings.appearance), [settings.appearance]);

  // Focus follows navigation, not snapshot refreshes of the same group.
  const groupId = group ? groupKey(group) : null;
  useEffect(() => {
    if (groupId) detailHeading.current?.focus();
  }, [groupId]);

  useEffect(() => {
    try {
      localStorage.setItem(appearanceKey, JSON.stringify(settings.appearance));
    } catch {
      // Storage can be unavailable; the theme then resolves after settings load.
    }
  }, [settings.appearance]);

  /**
   * Starts a scan. `after` keeps a message, such as a cleanup result, on screen. A
   * background scan, started by AgentTrim rather than the user, leaves the current message
   * alone and stays quiet when it cannot start, for example during a cleanup.
   */
  async function scan(
    after: { text: string; error: boolean } | null = null,
    background = false,
  ) {
    // Keep the current page during a scan. Sample groups do not exist in a real snapshot.
    if (demo) setGroup(null);
    setDemo(false);
    setFailure([]);
    if (!background) setNotice(after);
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
        if (autoPending.current) {
          autoPending.current = false;
          // After this render, so the tick no longer sees a running scan.
          setTimeout(() => void autoTick.current(), 0);
        }
        if (message.outcome === "complete" || message.outcome === "partial") {
          void getSnapshot()
            .then((next) => {
              setSnapshot((old) =>
                old && next && old.scanId > next.scanId ? old : next,
              );
              // Stay on the open group when it still exists in the new snapshot.
              setGroup((open) =>
                open
                  ? (next?.groups.find(
                      (item) => groupKey(item) === groupKey(open),
                    ) ?? null)
                  : null,
              );
            })
            .catch((error) => setNotice({ text: String(error), error: true }));
        } else {
          setFailure(message.sources);
          const cancelled = message.outcome === "cancelled";
          const unsupported =
            message.sources.length > 0 &&
            message.sources.every((source) => "unsupportedPlatform" in source.issues);
          const text = cancelled
            ? "Scan cancelled. Previous results are unchanged."
            : message.outcome === "settingsChanged"
              ? "Scan scope changed. Start another scan to refresh results."
              : unsupported
                ? `Scanning is not supported on ${platformNames[platform]}. It runs on macOS, Windows, and Linux.`
                : "No enabled source could be scanned. Review your source folders.";
          setNotice({ text, error: !cancelled });
          if (cancelled)
            requestAnimationFrame(() => scanButton.current?.focus());
        }
      });
      if (!finished) activeScan.current = id;
    } catch (error) {
      setScanning(false);
      if (!background) setNotice({ text: String(error), error: true });
    }
  }

  const scanNow = useRef(scan);
  scanNow.current = scan;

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
      const total = matching.reduce((sum, item) => sum + BigInt(item.bytes), 0n);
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
            ) : (
              <span class="toolbar-title" {...dragRegion}>
                {provider === "all"
                  ? "Storage Overview"
                  : providerNames[provider]}
              </span>
            )}
            {demo && view === "projects" && <span class="badge">Sample</span>}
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
                  <div class="setting-row">
                    <div class="setting-copy">
                      <strong>Accent color</strong>
                      <p>
                        Highlight color for buttons, selections, and active
                        controls.
                      </p>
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
                        Translucent sidebar and toolbar. Off uses opaque
                        surfaces.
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
                <p class="settings-footnote">
                  {desktop
                    ? "Read-only scans. Exclusions match paths inside each folder."
                    : "Open the desktop app to change folders or start a scan."}
                </p>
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
                  <h2>Cleanup rules</h2>
                  <ul class="settings-card source-list">
                    {settings.sources.map((source) => (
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
                        onChange={(policy) => savePolicy(source.provider, policy)}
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
                        setSettings(await saveAutomation(schedule, lowSpaceGib));
                        if (schedule !== "off") void autoTick.current();
                      }}
                    />
                  </ul>
                  <p class="settings-footnote">
                    Keeps the {KEEP_NEWEST} newest per project and anything from
                    the last 24h. Deletions go to Trash.
                  </p>
                </section>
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
              onRuleChange={
                desktop && !demo && group.project !== null
                  ? (rule) => saveRule(group.project as string, rule)
                  : undefined
              }
              onReviewRule={
                desktop && !demo && !report.restored && group.project !== null
                  ? () =>
                      setRuleDialog({
                        provider: group.provider,
                        project: group.project as string,
                      })
                  : undefined
              }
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
                selected={provider}
                onSelectProvider={setProvider}
              />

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

function Unavailable() {
  return (
    <>
      <span aria-hidden="true">—</span>
      <span class="sr-only">Unavailable</span>
    </>
  );
}

/** Total storage, split by provider in one capacity bar. Its legend is the provider list, and
 * selecting a provider filters the projects below. Per-project detail lives in the table. */
function AnalyticsStrip({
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
        {providerTotals.map(({ id, source, total, conversations, fraction }) => {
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
        })}
      </ul>
    </section>
  );
}

function percent(fraction: number) {
  return fraction > 0 && fraction < 1 ? "<1%" : `${Math.round(fraction)}%`;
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

function SortMark({ active }: { active: boolean }) {
  return active ? (
    <>
      <ArrowDown size={11} aria-hidden="true" />
      <span class="sr-only">, sorted descending</span>
    </>
  ) : null;
}

function ProjectTable({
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
        <span role="columnheader" class="col-location">Location</span>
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
            <span role="cell" class="location-cell" title={item.project ?? undefined}>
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

function ProjectDetail({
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
}) {
  const [sort, setSort] = useState<Sort>("size");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [cleanup, setCleanup] = useState<CleanupSelection | null>(null);
  const canClean = desktop && !demo;
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<Page | null>(null);
  const [error, setError] = useState("");
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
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
                <span>Its cleanup rule also covers {elsewhere.join(" and ")}</span>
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
                    page.entries.every((entry) => selected.has(entry.conversationId))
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
            <span class="col-location" aria-hidden="true">Location</span>
            <span class="col-sort-head" aria-hidden="true">
              Modified <SortMark active={sort === "modified"} />
            </span>
            <span class="col-num col-share" aria-hidden="true">Share</span>
            <span class="col-num col-size-head" aria-hidden="true">
              Size <SortMark active={sort === "size"} />
            </span>
          </div>
          <ul class="entries">
            {page.entries.map((entry) => {
              const pct =
                groupBytes === 0n
                  ? 0
                  : Number((BigInt(entry.bytes) * 100_000n) / groupBytes) / 1000;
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
                        {entry.archived && (
                          <span class="entry-tag">Archived</span>
                        )}
                        {entry.mapping === "compressed" && (
                          <span class="entry-tag">Compressed</span>
                        )}
                      </span>
                      <span class="entry-location-cell" title={entry.paths.join("\n")}>
                        <span class="entry-location">
                          <bdi>{entry.paths[0]}</bdi>
                        </span>
                        {entry.paths.length > 1 && (
                          <span class="entry-more">+{entry.paths.length - 1}</span>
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
                        <span class="share-pct num">
                          {percent(pct)}
                        </span>
                      </span>
                      <strong class="entry-size num">
                        {formatSize(entry.bytes)}
                      </strong>
                    </summary>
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
                          <dt>{index === 0 ? (entry.paths.length > 1 ? "Storage paths" : "Storage path") : ""}</dt>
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

function shortFailureReason(reason: string) {
  return reason
    .replace(/^Codex refused:\s*/i, "")
    .replace(
      /\b([0-9a-f]{8})-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi,
      "$1…",
    );
}

function autoNotice(result: AutoReport) {
  const parts: string[] = [];
  if (result.deleted > 0)
    parts.push(
      `Auto-deleted ${result.deleted.toLocaleString()} ${result.deleted === 1 ? "conversation" : "conversations"} (${formatSize(String(result.bytes))})`,
      result.backups.some((backup) => backup.kind === "folder")
        ? "Backup in app data folder"
        : "Backup in Trash",
    );
  if (result.failed > 0)
    parts.push(
      `${result.failed.toLocaleString()} failed${result.firstFailure ? ` (${shortFailureReason(result.firstFailure)})` : ""}`,
    );
  if (result.kept)
    parts.push(
      `${result.kept.toLocaleString()} kept (excluded path or no project)`,
    );
  for (const skip of result.skipped)
    parts.push(`Skipped ${providerNames[skip.provider]}: ${skip.reason}`);
  return {
    text: parts.join(" · "),
    error: result.failed > 0 || result.skipped.length > 0,
  };
}

function cleanupNotice(result: CleanupReport) {
  const parts = [
    `Deleted ${result.deleted.toLocaleString()} ${result.deleted === 1 ? "conversation" : "conversations"} (${formatSize(result.bytes)})`,
  ];
  if (result.backup?.kind === "trash") parts.push("Backup in Trash");
  else if (result.backup?.kind === "folder")
    parts.push(`Backup at ${result.backup.path}`);
  if (result.alsoRemoved?.length)
    parts.push(
      `Codex also removed ${result.alsoRemoved.length.toLocaleString()} subagent ${result.alsoRemoved.length === 1 ? "thread" : "threads"} (in backup)`,
    );
  if (result.skipped?.length)
    parts.push(`${result.skipped.length.toLocaleString()} kept (excluded path)`);
  if (result.failed.length)
    parts.push(
      `${result.failed.length.toLocaleString()} failed (${shortFailureReason(result.failed[0].reason)})`,
    );
  return { text: parts.join(" · "), error: result.failed.length > 0 };
}

function useCleanupProgress(running: boolean) {
  const [progress, setProgress] = useState<CleanupProgress | null>(null);
  useEffect(() => {
    if (!running) {
      setProgress(null);
      return;
    }
    let active = true;
    let unlisten: (() => void) | undefined;
    void listenCleanupProgress((next) => {
      if (active) setProgress(next);
    }).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [running]);
  return progress;
}

function CleanupProgressBar({ progress }: { progress: CleanupProgress }) {
  const pct = Math.round((progress.done / Math.max(progress.total, 1)) * 100);
  return (
    <div class="sheet-progress" aria-live="polite">
      <div class="sheet-progress-track">
        <div class="sheet-progress-fill" style={{ width: `${pct}%` }} />
      </div>
      <div class="sheet-progress-label">
        <span>
          {progress.currentId ? (
            <>
              Deleting <code>{progress.currentId.slice(0, 8)}</code>
            </>
          ) : (
            "Backing up…"
          )}
        </span>
        <span>
          {progress.done.toLocaleString()} / {progress.total.toLocaleString()}
        </span>
      </div>
    </div>
  );
}

/** Conversations a cleanup leaves alone because they hold an excluded path. */
function ExcludedNote({ count, bytes }: { count: number; bytes: string }) {
  return (
    <p class="sheet-note">
      {count.toLocaleString()} {count === 1 ? "conversation is" : "conversations are"}{" "}
      kept ({formatSize(bytes)}): {count === 1 ? "it contains" : "each contains"} an
      excluded path. Totals above leave {count === 1 ? "it" : "them"} out.
    </p>
  );
}

export function CleanupDialog({
  selection,
  label,
  onClose,
  onDone,
}: {
  selection: CleanupSelection;
  label: string;
  onClose: () => void;
  onDone: (report: CleanupReport) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const [plan, setPlan] = useState<CleanupPlan | null>(null);
  const [error, setError] = useState("");
  const [running, setRunning] = useState(false);
  /** Bumped to review again after a confirmation failed and used up the plan. */
  const [review, setReview] = useState(0);
  const [stale, setStale] = useState(false);
  const progress = useCleanupProgress(running);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  useEffect(() => {
    // A new selection or review drops the old plan first, so Delete is never enabled for a
    // list the user has not seen.
    setPlan(null);
    setError("");
    setStale(false);
    let live = true;
    planCleanup(selection)
      .then((next) => live && setPlan(next))
      .catch((failure) => live && setError(String(failure)));
    return () => {
      live = false;
    };
  }, [selection, review]);

  async function confirm() {
    if (!plan || plan.planId === null || running) return;
    const planId = plan.planId;
    setRunning(true);
    setError("");
    try {
      onDone(await runCleanup(planId));
    } catch (failure) {
      // The plan is used up either way; a new review is needed to try again.
      setPlan(null);
      setStale(true);
      setError(String(failure));
      setRunning(false);
    }
  }

  const provider = providerNames[selection.provider];
  const count = plan?.count ?? selection.conversationIds?.length ?? 0;
  const noun = count === 1 ? "conversation" : "conversations";
  return (
    <dialog
      ref={dialog}
      class="sheet"
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        if (!running) onClose();
      }}
    >
      <div class="sheet-head">
        <div class="sheet-icon" aria-hidden="true">
          <Trash2 size={18} />
        </div>
        <div>
          <h2 id={titleId}>
            {plan
              ? `Delete ${count.toLocaleString()} ${noun}?`
              : "Preparing cleanup…"}
          </h2>
          {plan && (
            <p class="sheet-sub">
              <strong>{formatSize(plan.bytes)}</strong> · {provider} · {label}
            </p>
          )}
        </div>
      </div>
      {plan && (
        <p class="sheet-note">
          {selection.provider === "claude"
            ? "Moves session files to Trash; open sessions are skipped."
            : selection.provider === "codex"
              ? "Backup goes to Trash. Codex also deletes subagent threads; they are backed up too."
              : "Backup goes to Trash."}
        </p>
      )}
      {plan && plan.excluded > 0 && <ExcludedNote count={plan.excluded} bytes={plan.excludedBytes} />}
      {running && (
        <CleanupProgressBar
          progress={progress ?? { done: 0, total: count, currentId: "" }}
        />
      )}
      {plan?.blocker && (
        <p class="sheet-alert" role="alert">
          <CircleAlert size={13} aria-hidden="true" />
          <span>{plan.blocker}</span>
        </p>
      )}
      {error && (
        <p class="sheet-alert" role="alert">
          <CircleAlert size={13} aria-hidden="true" />
          <span>{error}</span>
        </p>
      )}
      <div class="sheet-actions">
        {stale && (
          <button
            type="button"
            class="tb-btn"
            disabled={running}
            onClick={() => setReview((value) => value + 1)}
          >
            Review again
          </button>
        )}
        <button
          type="button"
          class="tb-btn"
          disabled={running}
          onClick={onClose}
          autoFocus
        >
          Cancel
        </button>
        <button
          type="button"
          class="tb-btn destructive"
          disabled={!plan || plan.planId === null || !!plan.blocker || running}
          onClick={() => void confirm()}
        >
          {running ? (
            <>
              <span class="spinner" aria-hidden="true" /> Deleting…
            </>
          ) : (
            "Delete"
          )}
        </button>
      </div>
    </dialog>
  );
}

const ageChoices = [7, 14, 30, 60, 90, 180, 365];
const sizeChoices = [1, 2, 5, 10, 20, 50, 100];
const ageLabel = (days: number) =>
  days === 365 ? "1 year" : `${days} ${days === 1 ? "day" : "days"}`;
const sizeLabel = (mib: number) =>
  mib % 1024 === 0 ? `${mib / 1024} GiB` : `${mib} MiB`;
const ageOptions: readonly SelectOption<string>[] = [
  { value: "off", label: "Never" },
  ...ageChoices.map((days) => ({ value: String(days), label: ageLabel(days) })),
];
const sizeOptions: readonly SelectOption<string>[] = [
  { value: "off", label: "No limit" },
  ...sizeChoices.map((gib) => ({
    value: String(gib * 1024),
    label: sizeLabel(gib * 1024),
  })),
];
const isActive = (policy: Policy) =>
  policy.maxAgeDays !== null || policy.maxMib !== null;

/** A project rule as a dropdown value: "rules", "keep", or "age:30". */
const ruleValue = (rule: ProjectRule | null) =>
  !rule ? "rules" : rule.kind === "keep" ? "keep" : `age:${rule.days}`;
const parseRuleValue = (value: string): ProjectRule | null =>
  value === "rules"
    ? null
    : value === "keep"
      ? { kind: "keep" }
      : { kind: "maxAge", days: Number(value.slice(4)) };
const projectRuleOptions: readonly SelectOption<string>[] = [
  { value: "rules", label: "Follow rules" },
  { value: "keep", label: "Always keep" },
  ...ageChoices.map((days) => ({
    value: `age:${days}`,
    label: `Delete after ${ageLabel(days)}`,
  })),
];
function projectOptionsWithPolicy(
  policy: Policy,
): readonly SelectOption<string>[] {
  const parts: string[] = [];
  if (policy.maxAgeDays !== null) parts.push(ageLabel(policy.maxAgeDays));
  if (policy.maxMib !== null) parts.push(sizeLabel(policy.maxMib));
  const inherited = parts.length ? parts.join(", ") : "Off";
  return [
    { value: "rules", label: `Follow rules (${inherited})` },
    ...projectRuleOptions.slice(1),
  ];
}

/** Projects with their own rule, with a way to return each to its provider's rule. */
function ProjectRulesRow({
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
function RuleRow({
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
              value={policy.maxAgeDays === null ? "off" : String(policy.maxAgeDays)}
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

const scheduleOptions: readonly SelectOption<Schedule>[] = [
  { value: "off", label: "Only when I apply them" },
  { value: "launch", label: "When AgentTrim opens" },
  { value: "daily", label: "Daily while open" },
];
const spaceOptions: readonly SelectOption<string>[] = [
  { value: "any", label: "Always" },
  ...[10, 20, 50, 100].map((gib) => ({
    value: String(gib),
    label: `Below ${gib} GiB free`,
  })),
];

/** When rules run without being applied by hand, and what the last run did. */
function AutomationRow({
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

export function RetentionDialog({
  provider,
  project,
  scanId,
  onClose,
  onDone,
}: {
  provider: Provider;
  project?: string;
  scanId: number;
  onClose: () => void;
  onDone: (report: CleanupReport) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const [plan, setPlan] = useState<RetentionPlan | null>(null);
  const [error, setError] = useState("");
  const [running, setRunning] = useState(false);
  /** Bumped to review again after a confirmation failed and used up the plan. */
  const [review, setReview] = useState(0);
  const [stale, setStale] = useState(false);
  const progress = useCleanupProgress(running);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  useEffect(() => {
    // A new snapshot, provider or project drops the old plan at once: Delete stays off
    // until the list for the new one arrives, and a late answer for the old one is ignored.
    setPlan(null);
    setError("");
    setStale(false);
    let live = true;
    reviewRetention(scanId, provider, project)
      .then((next) => live && setPlan(next))
      .catch((failure) => live && setError(String(failure)));
    return () => {
      live = false;
    };
  }, [scanId, provider, project, review]);

  async function confirm() {
    if (!plan || plan.planId === null || running) return;
    const planId = plan.planId;
    setRunning(true);
    setError("");
    try {
      onDone(await runRetention(planId));
    } catch (failure) {
      setPlan(null);
      setStale(true);
      setError(String(failure));
      setRunning(false);
    }
  }

  const name = providerNames[provider];
  const count = plan?.count ?? 0;
  const shown = plan?.projects.slice(0, 5) ?? [];
  const more = (plan?.projects.length ?? 0) - shown.length;
  return (
    <dialog
      ref={dialog}
      class="sheet"
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        if (!running) onClose();
      }}
    >
      <div class="sheet-head">
        <div class="sheet-icon" aria-hidden="true">
          <Trash2 size={18} />
        </div>
        <div>
          <h2 id={titleId}>
            {plan
              ? `Delete ${count.toLocaleString()} ${count === 1 ? "conversation" : "conversations"}?`
              : "Checking rule…"}
          </h2>
          {plan && count > 0 && (
            <p class="sheet-sub">
              <strong>{formatSize(plan.bytes)}</strong> · {name}
              {project ? ` · ${shortPath(project).split(/[\\/]/).pop()}` : ""}
            </p>
          )}
        </div>
      </div>
      {plan && count > 0 && (
        <>
          {!project && shown.length > 0 && (
            <ul class="sheet-projects" aria-label="Affected projects">
              {shown.map((item) => (
                <li key={item.project ?? ""}>
                  <bdi class="sheet-project-name">
                    {item.project ? shortPath(item.project) : "Unassigned"}
                  </bdi>
                  <span class="num">
                    {item.count.toLocaleString()} · {formatSize(item.bytes)}
                  </span>
                </li>
              ))}
              {more > 0 && (
                <li class="sheet-projects-more">
                  and {more.toLocaleString()} more{" "}
                  {more === 1 ? "project" : "projects"}
                </li>
              )}
            </ul>
          )}
          {project && plan.entries.length > 0 && (
            <ul class="sheet-entries" aria-label="Conversations to delete">
              {plan.entries.map((item) => (
                <li key={item.conversationId}>
                  <span class="sheet-entry-id">
                    {item.conversationId.slice(0, 8)}
                  </span>
                  <span class="sheet-entry-date">
                    {item.modifiedAt ? formatDate(item.modifiedAt) : "Unknown"}
                  </span>
                  <span class="num">{formatSize(item.bytes)}</span>
                </li>
              ))}
            </ul>
          )}
          <p class="sheet-note">
            Moves to Trash · Keeps {KEEP_NEWEST} newest per project & last 24h.
          </p>
        </>
      )}
      {running && (
        <CleanupProgressBar
          progress={progress ?? { done: 0, total: count, currentId: "" }}
        />
      )}
      {plan && count === 0 && (
        <p class="sheet-note">Nothing matches this rule now.</p>
      )}
      {plan && plan.excluded > 0 && <ExcludedNote count={plan.excluded} bytes={plan.excludedBytes} />}
      {plan?.blocker && (
        <p class="sheet-alert" role="alert">
          <CircleAlert size={13} aria-hidden="true" />
          <span>{plan.blocker}</span>
        </p>
      )}
      {error && (
        <p class="sheet-alert" role="alert">
          <CircleAlert size={13} aria-hidden="true" />
          <span>{error}</span>
        </p>
      )}
      <div class="sheet-actions">
        {stale && (
          <button
            type="button"
            class="tb-btn"
            disabled={running}
            onClick={() => setReview((value) => value + 1)}
          >
            Review again
          </button>
        )}
        <button
          type="button"
          class="tb-btn"
          disabled={running}
          onClick={onClose}
          autoFocus
        >
          Cancel
        </button>
        <button
          type="button"
          class="tb-btn destructive"
          disabled={
            !plan || !count || plan.planId === null || !!plan.blocker || running
          }
          onClick={() => void confirm()}
        >
          {running ? (
            <>
              <span class="spinner" aria-hidden="true" /> Deleting…
            </>
          ) : (
            "Delete"
          )}
        </button>
      </div>
    </dialog>
  );
}

function CopyButton({
  value,
  label,
  copied,
  onCopy,
}: {
  value: string;
  label: string;
  copied: boolean;
  onCopy: (value: string) => void;
}) {
  return (
    <button
      type="button"
      class="copy-btn"
      aria-label={copied ? "Copied" : `Copy ${label}`}
      title={copied ? "Copied" : "Copy"}
      onClick={() => onCopy(value)}
    >
      {copied ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
    </button>
  );
}

function SourceStatus({
  enabled,
  coverage,
}: {
  enabled: boolean;
  coverage: Coverage | undefined;
}) {
  if (!enabled)
    return <p class="source-status">Not included in scans.</p>;
  if (desktop && !canScan)
    return (
      <p class="source-status">
        Scanning runs on macOS, Windows, and Linux.
      </p>
    );
  if (!coverage)
    return <p class="source-status">Not scanned yet.</p>;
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

const exclusionExamples: Record<Provider, string> = {
  codex: "sessions/2025",
  antigravity: "brain/<conversation-id>",
  claude: "projects/<folder>",
};

/** One provider in the Storage locations list. The switch and folder picker apply at once,
 * as in macOS System Settings; exclusions are typed, so they apply with Save. */
function SourceRow({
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
          <strong>{name}</strong>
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

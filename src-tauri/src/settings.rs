use crate::cleanup_plan::Plans;
use crate::error::{AppError, SNAPSHOT_REPLACED, SOURCE_DISABLED};
use crate::retention::{Automation, MAX_PROJECT_RULES, Policy, ProjectRule, Schedule};
use crate::scan::ScanState;
use agenttrim_scanner::{Provider, Source};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    path::{Component, Path, PathBuf},
    sync::{Mutex, MutexGuard},
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Accent {
    #[default]
    Blue,
    #[serde(alias = "teal")]
    Sky,
    Emerald,
    Amber,
    #[serde(alias = "rose")]
    Coral,
    Graphite,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    theme: Theme,
    transparency: bool,
    #[serde(default)]
    accent: Accent,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceSettings {
    provider: Provider,
    root: PathBuf,
    enabled: bool,
    exclusions: Vec<PathBuf>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    version: u32,
    sources: Vec<SourceSettings>,
    appearance: Appearance,
    /// Cleanup rules by provider. Missing in settings saved before rules existed.
    #[serde(default)]
    retention: BTreeMap<Provider, Policy>,
    /// Projects with their own cleanup rule, by project path, under every provider.
    #[serde(default)]
    projects: BTreeMap<String, ProjectRule>,
    /// Conversations the user pinned: never selected by a rule, and deleted by hand only
    /// after a separate confirmation. Missing in settings saved before pins existed.
    #[serde(default)]
    pins: BTreeSet<Pin>,
    /// When rules run without being applied by hand. Off unless the user turns it on.
    #[serde(default)]
    automation: Automation,
    /// Scan when AgentTrim opens, and when its window returns after a while.
    #[serde(default = "yes")]
    scan_on_open: bool,
}

/// A pinned conversation. The source root is part of the key, so the same ID under another
/// root, or after the root changes, is not pinned.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub provider: Provider,
    pub root: PathBuf,
    pub conversation_id: String,
}

pub const MAX_PINS: usize = 5000;

fn yes() -> bool {
    true
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    settings: Settings,
    scope_revision: u64,
    read_warning: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    provider: Provider,
    candidate_id: Option<u64>,
    enabled: bool,
    exclusions: Vec<PathBuf>,
}

struct Inner {
    settings: Settings,
    scope_revision: u64,
    /// Bumped whenever something that decides what a rule deletes changes: a provider rule,
    /// a project rule, or a pin. Appearance and schedule changes leave it alone.
    rules_revision: u64,
    read_warning: bool,
    next_id: u64,
    candidates: BTreeMap<Provider, (u64, PathBuf)>,
}

pub struct Store {
    path: PathBuf,
    home: PathBuf,
    inner: Mutex<Inner>,
}

impl Store {
    pub fn new(path: PathBuf, home: PathBuf) -> Self {
        let default_codex = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .filter(|candidate| {
                valid_root(candidate, &home)
                    && !candidate.starts_with(home.join(".gemini/antigravity"))
                    && !home.join(".gemini/antigravity").starts_with(candidate)
            })
            .unwrap_or_else(|| home.join(".codex"));
        let default_antigravity = home.join(".gemini/antigravity");
        let default_claude = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .filter(|candidate| {
                valid_root(candidate, &home)
                    && !candidate.starts_with(&default_codex)
                    && !default_codex.starts_with(candidate)
                    && !candidate.starts_with(&default_antigravity)
                    && !default_antigravity.starts_with(candidate)
            })
            .unwrap_or_else(|| home.join(".claude"));
        // Enable a default only when its folder exists, so a missing provider does not mark
        // every scan as partial. The user can still enable it in Settings.
        let defaults = Settings {
            version: 1,
            sources: vec![
                SourceSettings {
                    provider: Provider::Codex,
                    enabled: default_codex.is_dir(),
                    root: default_codex,
                    exclusions: vec![],
                },
                SourceSettings {
                    provider: Provider::Antigravity,
                    enabled: default_antigravity.is_dir(),
                    root: default_antigravity,
                    exclusions: vec![],
                },
                SourceSettings {
                    provider: Provider::Claude,
                    enabled: default_claude.is_dir(),
                    root: default_claude,
                    exclusions: vec![],
                },
                // Read-only and unverified against a real profile: off until the user opts in.
                SourceSettings {
                    provider: Provider::Gemini,
                    enabled: false,
                    root: home.join(".gemini/tmp"),
                    exclusions: vec![],
                },
            ],
            appearance: Appearance {
                theme: Theme::System,
                transparency: true,
                accent: Accent::Blue,
            },
            retention: BTreeMap::new(),
            projects: BTreeMap::new(),
            pins: BTreeSet::new(),
            automation: Automation::default(),
            scan_on_open: true,
        };
        let (settings, read_warning) = match fs::read(&path) {
            Ok(data) => match serde_json::from_slice::<Settings>(&data) {
                Ok(mut settings) if settings.version == 1 => {
                    // Settings saved before a provider existed gain its default source, disabled
                    // when it would overlap a folder the user already chose.
                    for default in &defaults.sources {
                        if settings
                            .sources
                            .iter()
                            .all(|source| source.provider != default.provider)
                        {
                            let mut added = default.clone();
                            added.enabled &= settings.sources.iter().all(|source| {
                                !source.enabled
                                    || !(source.root.starts_with(&added.root)
                                        || added.root.starts_with(&source.root))
                            });
                            settings.sources.push(added);
                        }
                    }
                    if validate_sources(&settings.sources, &home).is_ok() {
                        (settings, false)
                    } else {
                        (defaults, true)
                    }
                }
                _ => (defaults, true),
            },
            Err(error) => (defaults, error.kind() != std::io::ErrorKind::NotFound),
        };
        Self {
            path,
            home,
            inner: Mutex::new(Inner {
                settings,
                scope_revision: 0,
                rules_revision: 0,
                read_warning,
                next_id: 0,
                candidates: BTreeMap::new(),
            }),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Inner>, String> {
        self.inner
            .lock()
            .map_err(|_| "Settings are unavailable.".into())
    }

    pub fn sources(&self) -> Result<(u64, Vec<Source>), String> {
        let inner = self.lock()?;
        if inner.read_warning {
            return Err("Review and save your sources before scanning.".into());
        }
        let sources = inner
            .settings
            .sources
            .iter()
            .filter(|source| source.enabled)
            .map(|source| Source {
                provider: source.provider,
                root: source.root.clone(),
                exclusions: source.exclusions.clone(),
            })
            .collect();
        Ok((inner.scope_revision, sources))
    }

    /// The scan scope and rules revisions, read together.
    pub fn revisions(&self) -> Result<(u64, u64), String> {
        let inner = self.lock()?;
        Ok((inner.scope_revision, inner.rules_revision))
    }

    /// The cleanup rule for a provider. A provider without one has no rule.
    pub fn policy(&self, provider: Provider) -> Result<Policy, String> {
        let inner = self.lock()?;
        Ok(inner
            .settings
            .retention
            .get(&provider)
            .cloned()
            .unwrap_or_default())
    }

    /// Every saved rule, by provider.
    pub fn policies(&self) -> Result<BTreeMap<Provider, Policy>, String> {
        Ok(self.lock()?.settings.retention.clone())
    }

    /// Every project's own rule, by project path.
    pub fn project_rules(&self) -> Result<BTreeMap<String, ProjectRule>, String> {
        Ok(self.lock()?.settings.projects.clone())
    }

    /// The pinned conversation IDs of a provider's current source.
    pub fn pinned(&self, provider: Provider) -> Result<HashSet<String>, String> {
        let inner = self.lock()?;
        let Some(source) = inner
            .settings
            .sources
            .iter()
            .find(|source| source.provider == provider)
        else {
            return Ok(HashSet::new());
        };
        Ok(inner
            .settings
            .pins
            .iter()
            .filter(|pin| pin.provider == provider && pin.root == source.root)
            .map(|pin| pin.conversation_id.clone())
            .collect())
    }

    /// Pins or unpins a conversation of the provider's current source. Returns whether
    /// anything changed; a change bumps the rules revision.
    pub fn set_pin(
        &self,
        provider: Provider,
        conversation_id: String,
        pinned: bool,
    ) -> Result<bool, String> {
        let mut inner = self.lock()?;
        if inner.read_warning {
            return Err("Review and save a source before pinning.".into());
        }
        let root = inner
            .settings
            .sources
            .iter()
            .find(|source| source.provider == provider)
            .map(|source| source.root.clone())
            .ok_or(SOURCE_DISABLED)?;
        let pin = Pin {
            provider,
            root,
            conversation_id,
        };
        let mut next = inner.settings.clone();
        let changed = if pinned {
            next.pins.insert(pin)
        } else {
            next.pins.remove(&pin)
        };
        if !changed {
            return Ok(false);
        }
        if next.pins.len() > MAX_PINS {
            return Err(format!("Up to {MAX_PINS} conversations can be pinned."));
        }
        self.persist(&next)?;
        inner.rules_revision += 1;
        inner.settings = next;
        Ok(true)
    }

    pub fn automation(&self) -> Result<Automation, String> {
        Ok(self.lock()?.settings.automation.clone())
    }

    /// Records an automatic run, so the next one waits for its schedule.
    pub fn record_automation(&self, update: impl FnOnce(&mut Automation)) -> Result<(), String> {
        let mut inner = self.lock()?;
        let mut next = inner.settings.clone();
        update(&mut next.automation);
        self.persist(&next)?;
        inner.settings = next;
        Ok(())
    }

    /// Runs `action` while the scan scope is still at `revision`. `Ok(None)` means it moved on.
    pub fn if_current<T>(
        &self,
        revision: u64,
        action: impl FnOnce() -> T,
    ) -> Result<Option<T>, String> {
        let inner = self.lock()?;
        Ok((inner.scope_revision == revision).then(action))
    }

    fn persist(&self, settings: &Settings) -> Result<(), String> {
        let write = || -> Result<(), Box<dyn std::error::Error>> {
            let parent = self.path.parent().ok_or("Missing settings directory")?;
            fs::create_dir_all(parent)?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            serde_json::to_writer(file.as_file_mut(), settings)?;
            file.as_file().sync_all()?;
            file.persist(&self.path)?;
            Ok(())
        };
        write().map_err(|_| "Could not save local settings.".into())
    }
}

fn view(inner: &Inner) -> View {
    View {
        settings: inner.settings.clone(),
        scope_revision: inner.scope_revision,
        read_warning: inner.read_warning,
    }
}

fn valid_root(path: &Path, home: &Path) -> bool {
    path.is_absolute()
        && path.to_str().is_some()
        && path.as_os_str().len() <= 4096
        && path != home
        && !home.starts_with(path)
        && path
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count()
            >= 2
        && !path
            .components()
            .any(|component| component == Component::ParentDir)
}

fn validate_sources(sources: &[SourceSettings], home: &Path) -> Result<(), String> {
    let providers = [
        Provider::Codex,
        Provider::Antigravity,
        Provider::Claude,
        Provider::Gemini,
    ];
    if sources.len() != providers.len()
        || providers
            .iter()
            .any(|provider| !sources.iter().any(|source| source.provider == *provider))
    {
        return Err("Expected one source for each provider.".into());
    }
    if sources.iter().any(|source| !valid_root(&source.root, home)) {
        return Err("Choose a dedicated data folder for each provider.".into());
    }
    let enabled: Vec<_> = sources.iter().filter(|source| source.enabled).collect();
    for (index, left) in enabled.iter().enumerate() {
        if enabled[index + 1..]
            .iter()
            .any(|right| left.root.starts_with(&right.root) || right.root.starts_with(&left.root))
        {
            return Err("Enabled source folders cannot overlap.".into());
        }
    }
    for source in sources {
        if source.exclusions.len() > 64
            || source.exclusions.iter().any(|path| {
                path.as_os_str().len() > 512
                    || path.as_os_str().is_empty()
                    || path
                        .components()
                        .any(|part| !matches!(part, Component::Normal(_)))
            })
        {
            return Err("Use up to 64 relative exclusion paths without parent traversal.".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub fn get_settings(store: State<'_, Store>) -> Result<View, String> {
    Ok(view(&*store.lock()?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    id: u64,
    path: PathBuf,
}

#[tauri::command]
pub async fn pick_source(app: AppHandle, provider: Provider) -> Result<Option<Candidate>, String> {
    let dialog_app = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog_app.dialog().file().blocking_pick_folder()
    })
    .await
    .map_err(|_| "Could not open the folder picker.")?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|_| "Select a local folder.")?;
    let store = app.state::<Store>();
    if !valid_root(&path, &store.home) {
        return Err("Select a dedicated local provider folder.".into());
    }
    let mut inner = store.lock()?;
    inner.next_id += 1;
    let id = inner.next_id;
    inner.candidates.insert(provider, (id, path.clone()));
    Ok(Some(Candidate { id, path }))
}

#[tauri::command]
pub fn save_settings(
    store: State<'_, Store>,
    source: Option<Change>,
    appearance: Option<Appearance>,
    scan_on_open: Option<bool>,
) -> Result<View, String> {
    let mut inner = store.lock()?;
    if inner.read_warning && source.is_none() {
        return Err("Review and save a source before changing appearance.".into());
    }
    let mut next = inner.settings.clone();
    if let Some(change) = &source {
        let target = next
            .sources
            .iter_mut()
            .find(|item| item.provider == change.provider)
            .ok_or("Unknown provider.")?;
        if let Some(id) = change.candidate_id {
            let (_, path) = inner
                .candidates
                .get(&change.provider)
                .filter(|(candidate, _)| id == *candidate)
                .ok_or("Choose the folder again before saving.")?;
            target.root.clone_from(path);
        }
        target.enabled = change.enabled;
        target.exclusions.clone_from(&change.exclusions);
    }
    if let Some(appearance) = appearance {
        next.appearance = appearance;
    }
    if let Some(scan_on_open) = scan_on_open {
        next.scan_on_open = scan_on_open;
    }
    validate_sources(&next.sources, &store.home)?;
    store.persist(&next)?;
    if inner.settings.sources != next.sources {
        inner.scope_revision += 1;
    }
    if let Some(change) = source {
        inner.candidates.remove(&change.provider);
    }
    inner.settings = next;
    inner.read_warning = false;
    Ok(view(&inner))
}

#[tauri::command]
pub fn save_retention(
    store: State<'_, Store>,
    plans: State<'_, Plans>,
    provider: Provider,
    policy: Policy,
) -> Result<View, String> {
    policy.validate()?;
    if !provider.can_clean() {
        return Err(crate::error::READ_ONLY.into());
    }
    let mut inner = store.lock()?;
    if inner.read_warning {
        return Err("Review and save a source before changing cleanup rules.".into());
    }
    let mut next = inner.settings.clone();
    if policy == Policy::default() {
        next.retention.remove(&provider);
    } else {
        next.retention.insert(provider, policy);
    }
    store.persist(&next)?;
    // Rules decide what a cleanup removes, not what a scan reads: the scan scope stays, and
    // reviews made under the old rule must be made again.
    if inner.settings.retention != next.retention {
        inner.rules_revision += 1;
        plans.clear_rules();
    }
    inner.settings = next;
    Ok(view(&inner))
}

/// Gives a project its own rule, or with `None` returns it to its provider's rule.
#[tauri::command]
pub fn save_project_rule(
    store: State<'_, Store>,
    plans: State<'_, Plans>,
    project: String,
    rule: Option<ProjectRule>,
) -> Result<View, String> {
    if let Some(rule) = &rule {
        rule.validate(&project)?;
    }
    let mut inner = store.lock()?;
    if inner.read_warning {
        return Err("Review and save a source before changing cleanup rules.".into());
    }
    let mut next = inner.settings.clone();
    match rule {
        Some(rule) => {
            next.projects.insert(project, rule);
            if next.projects.len() > MAX_PROJECT_RULES {
                return Err(format!(
                    "Up to {MAX_PROJECT_RULES} projects can have their own rule."
                ));
            }
        }
        None => {
            next.projects.remove(&project);
        }
    }
    store.persist(&next)?;
    if inner.settings.projects != next.projects {
        inner.rules_revision += 1;
        plans.clear_rules();
    }
    inner.settings = next;
    Ok(view(&inner))
}

/// Pins or unpins a conversation of the current snapshot. Every reviewed plan is dropped: a
/// pin changes what a rule selects and what a manual cleanup must confirm.
#[tauri::command]
pub fn save_pin(
    store: State<'_, Store>,
    plans: State<'_, Plans>,
    scans: State<'_, ScanState>,
    scan_id: u64,
    provider: Provider,
    conversation_id: String,
    pinned: bool,
) -> Result<View, AppError> {
    // Only a conversation the snapshot shows can be pinned; unpinning needs no such check,
    // so a pin whose conversation is gone can still be removed.
    if pinned && !scans.contains(scan_id, provider, &conversation_id)? {
        return Err(SNAPSHOT_REPLACED.into());
    }
    let changed = store.set_pin(provider, conversation_id, pinned)?;
    if changed {
        plans.clear();
    }
    let inner = store.lock()?;
    Ok(view(&inner))
}

#[tauri::command]
pub fn save_automation(
    store: State<'_, Store>,
    schedule: Schedule,
    low_space_gib: Option<u32>,
) -> Result<View, String> {
    if low_space_gib.is_some_and(|gib| !(1..=100_000).contains(&gib)) {
        return Err("Choose a free space threshold between 1 GiB and 100,000 GiB.".into());
    }
    let mut inner = store.lock()?;
    if inner.read_warning {
        return Err("Review and save a source before changing cleanup rules.".into());
    }
    let mut next = inner.settings.clone();
    next.automation.schedule = schedule;
    next.automation.low_space_gib = low_space_gib;
    store.persist(&next)?;
    inner.settings = next;
    Ok(view(&inner))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_saved_before_claude_gain_its_default_source() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().to_owned();
        let path = home.join("settings.json");
        let old = serde_json::json!({
            "version": 1,
            "sources": [
                { "provider": "codex", "root": home.join(".codex"), "enabled": true, "exclusions": [] },
                { "provider": "antigravity", "root": home.join(".gemini/antigravity"), "enabled": false, "exclusions": ["brain/x"] },
            ],
            "appearance": { "theme": "dark", "transparency": false },
        });
        fs::write(&path, old.to_string()).unwrap();
        let store = Store::new(path, home.clone());
        let inner = store.lock().unwrap();
        assert!(!inner.read_warning);
        let sources = &inner.settings.sources;
        assert_eq!(sources.len(), 4);
        assert_eq!(sources[1].exclusions, [PathBuf::from("brain/x")]);
        assert!(sources[2].provider == Provider::Claude);
        assert_eq!(sources[2].root, home.join(".claude"));
        // Missing folder: present but not enabled, so it does not mark scans partial.
        assert!(!sources[2].enabled);
        // Settings saved before accent existed default to Blue without triggering a warning.
        assert_eq!(inner.settings.appearance.accent, Accent::Blue);
    }

    #[test]
    fn settings_from_before_gemini_gain_it_turned_off_and_still_load() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        // Even an existing Gemini CLI folder stays off: the source is read-only and unverified.
        fs::create_dir_all(home.join(".gemini/tmp")).unwrap();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let path = home.join("settings.json");
        let old = serde_json::json!({
            "version": 1,
            "sources": [
                { "provider": "codex", "root": home.join(".codex"), "enabled": false, "exclusions": [] },
                { "provider": "antigravity", "root": home.join(".gemini/antigravity"), "enabled": true, "exclusions": [] },
                { "provider": "claude", "root": home.join(".claude"), "enabled": false, "exclusions": [] },
            ],
            "appearance": { "theme": "dark", "transparency": false },
            "retention": { "claude": { "maxAgeDays": 30, "maxMib": null } },
        });
        fs::write(&path, old.to_string()).unwrap();
        let store = Store::new(path, home.clone());
        {
            let inner = store.lock().unwrap();
            assert!(!inner.read_warning);
            let gemini = inner.settings.sources.last().unwrap();
            assert_eq!(gemini.provider, Provider::Gemini);
            assert_eq!(gemini.root, home.join(".gemini/tmp"));
            assert!(!gemini.enabled);
            // Its folder sits beside Antigravity's, so both can be on together.
            let mut both = inner.settings.sources.clone();
            both[3].enabled = true;
            assert!(validate_sources(&both, &home).is_ok());
        }
        assert_eq!(
            store.policy(Provider::Claude).unwrap().max_age_days,
            Some(30)
        );
        assert!(!Provider::Gemini.can_clean());
    }

    #[test]
    fn saved_accent_persists_across_reloads() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().to_owned();
        let path = home.join("settings.json");
        let saved = serde_json::json!({
            "version": 1,
            "sources": [
                { "provider": "codex", "root": home.join(".codex"), "enabled": false, "exclusions": [] },
                { "provider": "antigravity", "root": home.join(".gemini/antigravity"), "enabled": false, "exclusions": [] },
                { "provider": "claude", "root": home.join(".claude"), "enabled": false, "exclusions": [] },
            ],
            "appearance": { "theme": "dark", "transparency": true, "accent": "sky" },
        });
        fs::write(&path, saved.to_string()).unwrap();
        let store = Store::new(path, home);
        let inner = store.lock().unwrap();
        assert!(!inner.read_warning);
        assert_eq!(inner.settings.appearance.accent, Accent::Sky);
    }

    #[test]
    fn pins_survive_a_restart_and_belong_to_one_source_root() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().to_owned();
        let path = home.join("settings.json");
        let saved = serde_json::json!({
            "version": 1,
            "sources": [
                { "provider": "codex", "root": home.join(".codex"), "enabled": true, "exclusions": [] },
                { "provider": "antigravity", "root": home.join(".gemini/antigravity"), "enabled": false, "exclusions": [] },
                { "provider": "claude", "root": home.join(".claude"), "enabled": false, "exclusions": [] },
            ],
            "appearance": { "theme": "dark", "transparency": true },
        });
        fs::write(&path, saved.to_string()).unwrap();
        let store = Store::new(path.clone(), home.clone());
        // Settings saved before pins load with none.
        assert!(store.pinned(Provider::Codex).unwrap().is_empty());
        let (_, before) = store.revisions().unwrap();
        assert!(store.set_pin(Provider::Codex, "a".into(), true).unwrap());
        // Pinning twice changes nothing and keeps the revision.
        assert!(!store.set_pin(Provider::Codex, "a".into(), true).unwrap());
        let (_, after) = store.revisions().unwrap();
        assert_eq!(after, before + 1);
        // The same ID under another provider is not pinned.
        assert!(store.pinned(Provider::Claude).unwrap().is_empty());
        drop(store);

        let store = Store::new(path.clone(), home.clone());
        assert!(store.pinned(Provider::Codex).unwrap().contains("a"));
        // Another root for the same provider does not carry the pin.
        {
            let mut inner = store.lock().unwrap();
            inner.settings.sources[0].root = home.join("other-codex");
        }
        assert!(store.pinned(Provider::Codex).unwrap().is_empty());
        {
            let mut inner = store.lock().unwrap();
            inner.settings.sources[0].root = home.join(".codex");
        }
        assert!(store.set_pin(Provider::Codex, "a".into(), false).unwrap());
        drop(store);
        let store = Store::new(path, home);
        assert!(store.pinned(Provider::Codex).unwrap().is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn enabled_sources_cannot_overlap() {
        let home = Path::new("/home/me");
        let source = |provider, root: &str, enabled| SourceSettings {
            provider,
            root: PathBuf::from(root),
            enabled,
            exclusions: vec![],
        };
        let sources = |claude_root, enabled| {
            vec![
                source(Provider::Codex, "/home/me/.codex", true),
                source(Provider::Antigravity, "/home/me/.gemini/antigravity", true),
                source(Provider::Claude, claude_root, enabled),
                source(Provider::Gemini, "/home/me/.gemini/tmp", true),
            ]
        };
        assert!(validate_sources(&sources("/home/me/.claude", true), home).is_ok());
        assert!(validate_sources(&sources("/home/me/.codex/claude", true), home).is_err());
        assert!(validate_sources(&sources("/home/me/.codex/claude", false), home).is_ok());
        assert!(validate_sources(&sources("/home/me/.claude", true)[..2], home).is_err());
    }
}

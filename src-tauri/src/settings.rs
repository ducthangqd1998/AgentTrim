use agenttrim_scanner::{Provider, Source};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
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

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    theme: Theme,
    transparency: bool,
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
        let defaults = Settings {
            version: 1,
            sources: vec![
                SourceSettings {
                    provider: Provider::Codex,
                    root: default_codex,
                    enabled: true,
                    exclusions: vec![],
                },
                SourceSettings {
                    provider: Provider::Antigravity,
                    root: home.join(".gemini/antigravity"),
                    enabled: true,
                    exclusions: vec![],
                },
            ],
            appearance: Appearance {
                theme: Theme::System,
                transparency: true,
            },
        };
        let (settings, read_warning) = match fs::read(&path) {
            Ok(data) => match serde_json::from_slice::<Settings>(&data) {
                Ok(settings)
                    if settings.version == 1
                        && validate_sources(&settings.sources, &home).is_ok() =>
                {
                    (settings, false)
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

    pub fn if_current(&self, revision: u64, action: impl FnOnce()) -> bool {
        let Ok(inner) = self.lock() else { return false };
        if inner.scope_revision != revision {
            return false;
        }
        action();
        true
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
    let [left, right] = sources else {
        return Err("Expected two provider sources.".into());
    };
    if left.provider == right.provider
        || sources.iter().any(|source| !valid_root(&source.root, home))
    {
        return Err("Choose a dedicated data folder for each provider.".into());
    }
    if left.enabled
        && right.enabled
        && (left.root.starts_with(&right.root) || right.root.starts_with(&left.root))
    {
        return Err("Enabled source folders cannot overlap.".into());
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

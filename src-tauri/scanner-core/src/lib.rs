use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, sync::atomic::AtomicBool};

// Provider layouts and accounting are shared; `sys` confines every filesystem access to the
// source root on each supported OS.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "sys_unix.rs"]
mod sys;
#[cfg(windows)]
#[path = "sys_windows.rs"]
mod sys;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod walk;

/// Whether this build can scan. Other platforms report `unsupportedPlatform` per source.
pub const SUPPORTED: bool = cfg!(any(target_os = "linux", target_os = "macos", windows));

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Codex,
    Antigravity,
    Claude,
    /// Gemini CLI. Read-only: AgentTrim measures it and never deletes from it.
    Gemini,
}

impl Provider {
    /// Whether AgentTrim can delete this provider's conversations. A read-only provider is
    /// measured only; every cleanup of it is refused in the backend.
    pub fn can_clean(self) -> bool {
        !matches!(self, Self::Gemini)
    }
}

#[derive(Debug, Clone)]
pub struct Source {
    pub provider: Provider,
    pub root: PathBuf,
    pub exclusions: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub entries: Vec<Entry>,
    pub sources: Vec<Coverage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub provider: Provider,
    pub conversation_id: String,
    pub project: Option<String>,
    #[serde(
        serialize_with = "decimal_bytes",
        deserialize_with = "parse_decimal_bytes"
    )]
    pub bytes: u64,
    pub modified_at: Option<i64>,
    pub paths: Vec<String>,
    pub archived: Option<bool>,
    pub mapping: Mapping,
}

pub fn decimal_bytes<S: serde::Serializer>(bytes: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(bytes)
}

/// Reads a byte count written by `decimal_bytes`.
pub fn parse_decimal_bytes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u64, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(serde::de::Error::custom)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mapping {
    Recorded,
    NoMetadata,
    Compressed,
    ProviderUnverified,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub provider: Provider,
    pub recognized: bool,
    /// Issue codes, such as `skippedLinkOrMount`, with how often each occurred.
    pub issues: BTreeMap<String, usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

pub fn scan(
    sources: &[Source],
    cancelled: &AtomicBool,
    notify: impl FnMut(Provider, usize),
) -> Result<Inventory, Cancelled> {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    {
        walk::scan(sources, cancelled, notify)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (cancelled, notify);
        Ok(Inventory {
            entries: Vec::new(),
            sources: sources
                .iter()
                .map(|source| Coverage {
                    provider: source.provider,
                    recognized: false,
                    issues: BTreeMap::from([("unsupportedPlatform".to_owned(), 1)]),
                })
                .collect(),
        })
    }
}

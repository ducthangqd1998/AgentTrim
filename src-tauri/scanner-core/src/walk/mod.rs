//! Provider layouts, byte accounting, and project mapping, shared by every OS.
//!
//! All filesystem access goes through `sys`, which confines it to the source root.

use super::{Cancelled, Coverage, Entry, Inventory, Mapping, Provider, Source, sys};
use rusqlite::{Connection, DatabaseName, serialize::OwnedData};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsStr,
    io::{BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

mod antigravity;
mod claude;
mod codex;
mod gemini;
#[cfg(test)]
mod tests;

const MAX_DEPTH: usize = 64;

/// How far one source's traversal may go. Tests use small limits to reach them quickly.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// The deepest folder entered, counting the layout folders.
    pub depth: usize,
    /// The most directory entries examined.
    pub entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: MAX_DEPTH,
            entries: MAX_ENTRIES,
        }
    }
}

pub(crate) const MAX_ENTRIES: usize = 100_000;

const MAX_HEADER: usize = 64 * 1024;

/// Claude Code writes several records before the first one with a working directory.
const CLAUDE_HEADER: u64 = 256 * 1024;

/// Upper bound for reading Antigravity's summary database into memory.
const MAX_SUMMARY_DB: u64 = 64 * 1024 * 1024;

/// A coverage issue code, as shown in the UI.
pub(crate) type Code = &'static str;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Dir,
    File,
    /// A symbolic link, junction, or other reparse point. Never followed.
    Link,
    Other,
}

/// What `sys` reports for one filesystem object.
#[derive(Clone, Debug)]
pub(crate) struct Meta {
    pub kind: Kind,
    pub len: u64,
    /// Last modification, in seconds since the Unix epoch.
    pub mtime: Option<i64>,
    /// A precise modification stamp, compared to detect a change during a read.
    pub stamp: i128,
    /// Hard link count, when the platform reports it without opening the file.
    pub links: Option<u64>,
    /// Device or volume, and inode or file ID.
    pub id: (u64, u64),
}

pub(crate) fn scan(
    sources: &[Source],
    cancelled: &AtomicBool,
    notify: impl FnMut(Provider, usize),
) -> Result<Inventory, Cancelled> {
    scan_with(sources, cancelled, notify, Limits::default())
}

pub(crate) fn scan_with(
    sources: &[Source],
    cancelled: &AtomicBool,
    mut notify: impl FnMut(Provider, usize),
    limits: Limits,
) -> Result<Inventory, Cancelled> {
    let mut inventory = Inventory::default();
    for source in sources {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        notify(source.provider, 0);
        let mut reader = Reader {
            source,
            limits,
            seen: 0,
            issues: BTreeMap::new(),
            cancelled,
            last_notice: Instant::now(),
            notify: &mut notify,
        };
        let (recognized, entries) = match sys::open_root(&source.root) {
            Ok(root) => match source.provider {
                Provider::Codex => reader.codex(&root)?,
                Provider::Antigravity => reader.antigravity(&root)?,
                Provider::Claude => reader.claude(&root)?,
                Provider::Gemini => reader.gemini(&root)?,
            },
            Err(code) => {
                reader.issue(code);
                (false, Vec::new())
            }
        };
        if !recognized && reader.issues.is_empty() {
            reader.issue("unsupportedLayout");
        }
        inventory.entries.extend(entries);
        inventory.sources.push(Coverage {
            provider: source.provider,
            recognized,
            issues: reader
                .issues
                .into_iter()
                .map(|(code, count)| (code.to_owned(), count))
                .collect(),
        });
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(Cancelled);
    }
    Ok(inventory)
}

struct Reader<'a> {
    source: &'a Source,
    limits: Limits,
    seen: usize,
    issues: BTreeMap<Code, usize>,
    cancelled: &'a AtomicBool,
    last_notice: Instant,
    notify: &'a mut dyn FnMut(Provider, usize),
}

impl Reader<'_> {
    fn issue(&mut self, code: Code) {
        *self.issues.entry(code).or_default() += 1;
    }

    fn visit(&mut self) -> Result<bool, Cancelled> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        if self.seen == self.limits.entries {
            self.issues.insert("entryLimit", 1);
            return Ok(false);
        }
        self.seen += 1;
        if self.last_notice.elapsed() >= Duration::from_millis(125) {
            (self.notify)(self.source.provider, self.seen);
            self.last_notice = Instant::now();
        }
        Ok(true)
    }

    fn excluded(&self, path: &Path) -> bool {
        self.source
            .exclusions
            .iter()
            .any(|prefix| path.starts_with(prefix))
    }

    /// Opens a fixed layout directory. A missing optional directory is not an issue.
    fn directory(
        &mut self,
        parent: &sys::Handle,
        name: &str,
        optional: bool,
    ) -> Option<sys::Handle> {
        match sys::open_dir(parent, OsStr::new(name)) {
            Ok(dir) => Some(dir),
            Err("missingPath") if optional => None,
            Err(code) => {
                self.issue(code);
                None
            }
        }
    }

    /// Depth-first traversal. `file` receives each regular file with its parent directory.
    fn walk(
        &mut self,
        dir: &sys::Handle,
        path: &Path,
        depth: usize,
        file: &mut impl FnMut(&mut Self, &Path, &sys::Handle, &OsStr, &Meta),
    ) -> Result<(), Cancelled> {
        let children = match sys::list(dir) {
            Ok(children) => children,
            Err(code) => {
                self.issue(code);
                return Ok(());
            }
        };
        for child in children {
            let (name, meta) = match child {
                Ok(child) => child,
                Err(code) => {
                    self.issue(code);
                    break;
                }
            };
            if !self.visit()? {
                break;
            }
            let path = path.join(&name);
            if self.excluded(&path) {
                continue;
            }
            if sensitive_name(&path) {
                self.issue("skippedSensitiveName");
                continue;
            }
            let meta = match meta {
                Ok(meta) => meta,
                Err(code) => {
                    self.issue(code);
                    continue;
                }
            };
            match meta.kind {
                Kind::Dir if depth < self.limits.depth => match sys::open_dir(dir, &name) {
                    Ok(child) => self.walk(&child, &path, depth + 1, file)?,
                    Err(code) => self.issue(code),
                },
                Kind::Dir => self.issue("depthLimit"),
                Kind::File => file(self, &path, dir, &name, &meta),
                Kind::Link => self.issue("skippedLinkOrMount"),
                Kind::Other => self.issue("skippedSpecialFile"),
            }
        }
        Ok(())
    }

    /// Whether a layout child is a directory to enter. A link is reported and never followed.
    fn plain_dir(&mut self, meta: &Meta) -> bool {
        match meta.kind {
            Kind::Dir => true,
            Kind::Link => {
                self.issue("skippedLinkOrMount");
                false
            }
            _ => false,
        }
    }

    /// The children of a fixed layout directory, counted against the entry limit.
    fn children(
        &mut self,
        dir: &sys::Handle,
    ) -> Result<Vec<(std::ffi::OsString, Meta)>, Cancelled> {
        let mut out = Vec::new();
        let children = match sys::list(dir) {
            Ok(children) => children,
            Err(code) => {
                self.issue(code);
                return Ok(out);
            }
        };
        for child in children {
            let (name, meta) = match child {
                Ok(child) => child,
                Err(code) => {
                    self.issue(code);
                    break;
                }
            };
            if !self.visit()? {
                break;
            }
            match meta {
                Ok(meta) => out.push((name, meta)),
                Err(code) => self.issue(code),
            }
        }
        Ok(out)
    }
}

fn measure(entry: &mut Entry, meta: &Meta) {
    entry.bytes = entry.bytes.saturating_add(meta.len);
    if let Some(mtime) = meta.mtime {
        entry.modified_at = Some(entry.modified_at.map_or(mtime, |value| value.max(mtime)));
    }
}

/// Reads the whole file only if it is unchanged from `expected` before and after the read.
fn read_stable(
    parent: &sys::Handle,
    name: &OsStr,
    expected: &Meta,
    read: impl FnOnce(&mut std::fs::File) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let mut file = sys::open_file(parent, name, expected)?;
    let bytes = read(&mut file)?;
    let after = sys::file_meta(&file)?;
    (after.len == expected.len && after.stamp == expected.stamp && after.links == Some(1))
        .then_some(bytes)
}

/// A project label from an absolute path, normalized without touching the filesystem.
fn project_path(path: PathBuf) -> Option<String> {
    if !path.is_absolute()
        || path.as_os_str().len() > 4096
        || path.components().any(|part| part == Component::ParentDir)
    {
        return None;
    }
    Some(
        path.components()
            .collect::<PathBuf>()
            .to_string_lossy()
            .into_owned(),
    )
}

/// Credential and configuration names that are never opened or counted.
fn sensitive_name(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_ascii_lowercase();
        name == ".env"
            || name.starts_with(".env.")
            || matches!(
                name.as_str(),
                "auth.json"
                    | "credentials"
                    | "credentials.json"
                    | "secrets"
                    | "keys"
                    | "config.toml"
                    | "config.json"
            )
            || name.ends_with(".pem")
            || name.ends_with(".key")
    })
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, byte)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

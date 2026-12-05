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

const MAX_DEPTH: usize = 64;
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
    mut notify: impl FnMut(Provider, usize),
) -> Result<Inventory, Cancelled> {
    let mut inventory = Inventory::default();
    for source in sources {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Cancelled);
        }
        notify(source.provider, 0);
        let mut reader = Reader {
            source,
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
        if self.seen == MAX_ENTRIES {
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
                Kind::Dir if depth < MAX_DEPTH => match sys::open_dir(dir, &name) {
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

    fn codex(&mut self, root: &sys::Handle) -> Result<(bool, Vec<Entry>), Cancelled> {
        let mut recognized = false;
        let mut entries = BTreeMap::<PathBuf, Entry>::new();
        for (leaf, archived) in [("sessions", false), ("archived_sessions", true)] {
            let Some(dir) = self.directory(root, leaf, true) else {
                continue;
            };
            recognized = true;
            let scope = Path::new(leaf);
            if self.excluded(scope) {
                continue;
            }
            self.walk(&dir, scope, 1, &mut |reader, path, parent, name, meta| {
                let Some((id, compressed)) = rollout(path) else {
                    return;
                };
                // Plain and compressed siblings share one conversation entry.
                let key = if compressed {
                    path.with_extension("")
                } else {
                    path.to_owned()
                };
                let entry = entries.entry(key).or_insert_with(|| Entry {
                    provider: Provider::Codex,
                    conversation_id: id,
                    project: None,
                    bytes: 0,
                    modified_at: None,
                    paths: Vec::new(),
                    archived: Some(archived),
                    mapping: Mapping::Compressed,
                });
                measure(entry, meta);
                entry.paths.push(path.to_string_lossy().into_owned());
                if !compressed {
                    entry.project = read_project(parent, name, meta);
                    entry.mapping = if entry.project.is_some() {
                        Mapping::Recorded
                    } else {
                        reader.issue("unavailableProjectMetadata");
                        Mapping::NoMetadata
                    };
                }
            })?;
        }
        for entry in entries.values_mut() {
            entry.paths.sort();
        }
        Ok((recognized, entries.into_values().collect()))
    }

    fn antigravity(&mut self, root: &sys::Handle) -> Result<(bool, Vec<Entry>), Cancelled> {
        let brain = self.directory(root, "brain", true);
        let store = self.directory(root, "conversations", true);
        if brain.is_none() && store.is_none() {
            return Ok((false, Vec::new()));
        }
        let summaries = load_antigravity_summaries(root).unwrap_or_else(|| {
            self.issue("unavailableProjectMetadata");
            Summaries::default()
        });
        let projects = &summaries.rows;
        let mut entries = BTreeMap::<String, Entry>::new();
        // The conversation store: one `<id>.db` or `<id>.pb` per conversation, with SQLite
        // sidecars. Measured from directory metadata only; never opened.
        let scope = Path::new("conversations");
        if let Some(store) = store.filter(|_| !self.excluded(scope)) {
            for (name, meta) in self.children(&store)? {
                let Some(id) = name.to_str().and_then(conversation_file) else {
                    continue;
                };
                let path = scope.join(&name);
                if self.excluded(&path) {
                    continue;
                }
                match meta.kind {
                    Kind::File => {
                        let entry = antigravity_entry(&mut entries, projects, id);
                        measure(entry, &meta);
                        entry.paths.push(path.to_string_lossy().into_owned());
                    }
                    Kind::Link => self.issue("skippedLinkOrMount"),
                    Kind::Dir | Kind::Other => self.issue("skippedSpecialFile"),
                }
            }
        }

        // Artifacts: every regular file under `brain/<id>/`.
        let scope = Path::new("brain");
        if let Some(brain) = brain.filter(|_| !self.excluded(scope)) {
            for (name, meta) in self.children(&brain)? {
                let Some(id) = name.to_str().filter(|id| is_uuid(id)) else {
                    continue;
                };
                let path = scope.join(id);
                if self.excluded(&path) {
                    continue;
                }
                match meta.kind {
                    Kind::Dir => {}
                    Kind::Link => {
                        self.issue("skippedLinkOrMount");
                        continue;
                    }
                    _ => continue,
                }
                let dir = match sys::open_dir(&brain, &name) {
                    Ok(dir) => dir,
                    Err(code) => {
                        self.issue(code);
                        continue;
                    }
                };
                let entry = antigravity_entry(&mut entries, projects, id);
                entry.paths.push(path.to_string_lossy().into_owned());
                self.walk(&dir, &path, 2, &mut |_, path, _, _, meta| {
                    if !provider_database(path) {
                        measure(entry, meta);
                    }
                })?;
            }
        }
        for entry in entries.values_mut() {
            entry.paths.sort();
            summaries.date(entry);
        }
        Ok((true, entries.into_values().collect()))
    }

    /// Claude Code keeps one `projects/<folder>/<id>.jsonl` transcript per session, with
    /// subagent transcripts and tool results in `projects/<folder>/<id>/`, and file backups in
    /// `file-history/<id>/`. `<folder>` encodes the working directory; memory folders and other
    /// files beside the transcripts are not conversations and are not counted.
    fn claude(&mut self, root: &sys::Handle) -> Result<(bool, Vec<Entry>), Cancelled> {
        let Some(projects) = self.directory(root, "projects", true) else {
            return Ok((false, Vec::new()));
        };
        let mut entries = BTreeMap::<String, Entry>::new();
        let scope = Path::new("projects");
        let folders = if self.excluded(scope) {
            Vec::new()
        } else {
            self.children(&projects)?
        };
        for (folder, meta) in folders {
            let scope = scope.join(&folder);
            if self.excluded(&scope) || !self.plain_dir(&meta) {
                continue;
            }
            let dir = match sys::open_dir(&projects, &folder) {
                Ok(dir) => dir,
                Err(code) => {
                    self.issue(code);
                    continue;
                }
            };
            // Every transcript in a folder shares its working directory, so one that cannot be
            // read (still being written, say) takes the label of a sibling that can.
            let mut label = None;
            let mut ids = Vec::new();
            for (name, meta) in self.children(&dir)? {
                let Some(text) = name.to_str() else {
                    continue;
                };
                let (id, transcript) = match text.strip_suffix(".jsonl") {
                    Some(id) => (id, true),
                    None => (text, false),
                };
                let path = scope.join(&name);
                if !is_uuid(id) || self.excluded(&path) {
                    continue;
                }
                match (meta.kind, transcript) {
                    (Kind::File, true) => {
                        let entry = claude_entry(&mut entries, id);
                        measure(entry, &meta);
                        entry.paths.push(path.to_string_lossy().into_owned());
                        if entry.project.is_none() {
                            entry.project = read_claude_project(&dir, &name, &meta);
                        }
                        if label.is_none() {
                            label.clone_from(&entry.project);
                        }
                    }
                    (Kind::Dir, false) => {
                        let child = match sys::open_dir(&dir, &name) {
                            Ok(child) => child,
                            Err(code) => {
                                self.issue(code);
                                continue;
                            }
                        };
                        let entry = claude_entry(&mut entries, id);
                        entry.paths.push(path.to_string_lossy().into_owned());
                        self.walk(&child, &path, 3, &mut |_, _, _, _, meta| {
                            measure(entry, meta)
                        })?;
                    }
                    (Kind::Link, _) => {
                        self.issue("skippedLinkOrMount");
                        continue;
                    }
                    _ => continue,
                }
                ids.push(id.to_owned());
            }
            for id in ids {
                if let Some(entry) = entries.get_mut(&id).filter(|entry| entry.project.is_none()) {
                    entry.project.clone_from(&label);
                }
            }
        }

        // File backups taken during a session. They outlive a transcript that Claude Code has
        // already cleaned up, and are still storage that session holds.
        let scope = Path::new("file-history");
        if let Some(history) = self
            .directory(root, "file-history", true)
            .filter(|_| !self.excluded(scope))
        {
            for (name, meta) in self.children(&history)? {
                let Some(id) = name.to_str().filter(|id| is_uuid(id)) else {
                    continue;
                };
                let path = scope.join(id);
                if self.excluded(&path) || !self.plain_dir(&meta) {
                    continue;
                }
                let dir = match sys::open_dir(&history, &name) {
                    Ok(dir) => dir,
                    Err(code) => {
                        self.issue(code);
                        continue;
                    }
                };
                let entry = claude_entry(&mut entries, id);
                entry.paths.push(path.to_string_lossy().into_owned());
                self.walk(&dir, &path, 2, &mut |_, _, _, _, meta| measure(entry, meta))?;
            }
        }
        for entry in entries.values_mut() {
            // The transcript first, as the session's location; then its folders.
            entry
                .paths
                .sort_by_key(|path| (!path.ends_with(".jsonl"), path.clone()));
            if entry.project.is_some() {
                entry.mapping = Mapping::Recorded;
            } else {
                self.issue("unavailableProjectMetadata");
            }
        }
        Ok((true, entries.into_values().collect()))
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

fn antigravity_entry<'a>(
    entries: &'a mut BTreeMap<String, Entry>,
    summaries: &HashMap<String, Summary>,
    id: &str,
) -> &'a mut Entry {
    entries.entry(id.to_owned()).or_insert_with(|| {
        let project = summaries
            .get(id)
            .and_then(|summary| summary.project.clone());
        Entry {
            provider: Provider::Antigravity,
            conversation_id: id.to_owned(),
            mapping: if project.is_some() {
                Mapping::Recorded
            } else {
                Mapping::ProviderUnverified
            },
            project,
            bytes: 0,
            modified_at: None,
            paths: Vec::new(),
            archived: None,
        }
    })
}

fn claude_entry<'a>(entries: &'a mut BTreeMap<String, Entry>, id: &str) -> &'a mut Entry {
    entries.entry(id.to_owned()).or_insert_with(|| Entry {
        provider: Provider::Claude,
        conversation_id: id.to_owned(),
        project: None,
        bytes: 0,
        modified_at: None,
        paths: Vec::new(),
        archived: None,
        mapping: Mapping::NoMetadata,
    })
}

#[derive(Deserialize)]
struct ClaudeRecord {
    cwd: Option<PathBuf>,
}

/// The working directory of a Claude Code transcript: the first complete record within
/// CLAUDE_HEADER bytes that has a `cwd`. Early records (queue operations, snapshots) have none.
/// A transcript only grows by appending, so one still being written is read too, as long as
/// it is the same singly linked file and did not shrink.
fn read_claude_project(parent: &sys::Handle, name: &OsStr, meta: &Meta) -> Option<String> {
    if meta.links.is_some_and(|links| links != 1) {
        return None;
    }
    let mut file = sys::open_file(parent, name, meta)?;
    let mut prefix = Vec::new();
    (&mut file)
        .take(CLAUDE_HEADER)
        .read_to_end(&mut prefix)
        .ok()?;
    let after = sys::file_meta(&file)?;
    if after.len < meta.len || after.links != Some(1) {
        return None;
    }
    let complete = prefix.iter().rposition(|byte| *byte == b'\n')?;
    prefix[..complete]
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<ClaudeRecord>(line).ok())
        .find_map(|record| record.cwd)
        .and_then(project_path)
}

/// The conversation ID of a file in Antigravity's `conversations/` store: `<id>.pb`, or
/// `<id>.db` and its `-wal`, `-shm`, and `-journal` sidecars. Temporary files are ignored.
fn conversation_file(name: &str) -> Option<&str> {
    let (id, extension) = name.split_once('.')?;
    (is_uuid(id) && matches!(extension, "pb" | "db" | "db-wal" | "db-shm" | "db-journal"))
        .then_some(id)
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

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "type")]
    kind: String,
    payload: SessionMeta,
}
#[derive(Deserialize)]
struct SessionMeta {
    cwd: PathBuf,
}

/// The project from a plain rollout's first record, read up to MAX_HEADER bytes.
fn read_project(parent: &sys::Handle, name: &OsStr, meta: &Meta) -> Option<String> {
    // A multiply linked rollout stays unassigned without being opened.
    if meta.links.is_some_and(|links| links != 1) {
        return None;
    }
    let prefix = read_stable(parent, name, meta, |file| {
        let mut prefix = Vec::new();
        BufReader::new(file.take(MAX_HEADER as u64))
            .read_until(b'\n', &mut prefix)
            .ok()?;
        (prefix.last() == Some(&b'\n')).then_some(prefix)
    })?;
    let record: Record = serde_json::from_slice(&prefix).ok()?;
    (record.kind == "session_meta")
        .then(|| project_path(record.payload.cwd))
        .flatten()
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

/// What Antigravity's summary database records for one conversation.
#[derive(Debug, Default)]
struct Summary {
    project: Option<String>,
    /// The time of the conversation's last step, in seconds since the Unix epoch.
    modified_at: Option<i64>,
}

#[derive(Debug, Default)]
struct Summaries {
    rows: HashMap<String, Summary>,
    /// When the database file was last written. Its rows cover conversation files changed
    /// no later than this; a later change may be recorded only in the unread WAL.
    written: Option<i64>,
}

impl Summaries {
    /// Dates an entry by its conversation's last step rather than by file times. Copying or
    /// migrating Antigravity's data rewrites file times, while each conversation keeps the
    /// timestamps of its steps, from which Antigravity derives the summary's time. A file
    /// changed after the database was written is newer than the row, so its time is kept.
    fn date(&self, entry: &mut Entry) {
        let Some(time) = self
            .rows
            .get(&entry.conversation_id)
            .and_then(|summary| summary.modified_at)
        else {
            return;
        };
        let covered = entry
            .modified_at
            .is_none_or(|files| self.written.is_some_and(|written| files <= written));
        if covered {
            entry.modified_at = Some(time);
        }
    }
}

/// Best-effort project labels and conversation times from Antigravity's summary database.
///
/// The file is read through the confined handle and loaded into an in-memory SQLite database,
/// so SQLite never opens a provider path, takes a lock, or touches `-wal` and `-shm` sidecars.
/// A WAL-mode header is switched to rollback mode in the copy: rows not yet checkpointed are
/// not visible, and those conversations stay unassigned. Any change during the read discards
/// the result. `None` means the database exists but could not be used.
fn load_antigravity_summaries(root: &sys::Handle) -> Option<Summaries> {
    let name = OsStr::new("conversation_summaries.db");
    let meta = match sys::stat(root, name) {
        Ok(meta) => meta,
        Err("missingPath") => return Some(Summaries::default()),
        Err(_) => return None,
    };
    if meta.kind != Kind::File || meta.len > MAX_SUMMARY_DB {
        return None;
    }
    let mut bytes = read_stable(root, name, &meta, |file| {
        let mut bytes = Vec::with_capacity(meta.len as usize);
        file.take(MAX_SUMMARY_DB + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 == meta.len).then_some(bytes)
    })?;
    // Bytes 18 and 19 are the write and read format versions; 2 means WAL.
    if bytes.len() < 100 || !bytes.starts_with(b"SQLite format 3\0") {
        return None;
    }
    if bytes[18] == 2 && bytes[19] == 2 {
        bytes[18] = 1;
        bytes[19] = 1;
    }
    let mut conn = Connection::open_in_memory().ok()?;
    conn.deserialize(DatabaseName::Main, owned_data(&bytes)?, true)
        .ok()?;
    // `last_modified_time` is stored as text such as `2026-10-10 05:55:01.128477+00:00`;
    // an unset time is year 1, which converts to a negative number. Databases without the
    // column still provide projects.
    let mut stmt = conn
        .prepare(
            "SELECT conversation_id, workspace_uris, \
             CAST(strftime('%s', last_modified_time) AS INTEGER) FROM conversation_summaries",
        )
        .or_else(|_| {
            conn.prepare("SELECT conversation_id, workspace_uris, NULL FROM conversation_summaries")
        })
        .ok()?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })
        .ok()?;
    let mut summaries = Summaries {
        rows: HashMap::new(),
        written: meta.mtime,
    };
    for row in rows {
        let (id, raw_uris, modified_at) = row.ok()?;
        if summaries.rows.len() >= MAX_ENTRIES {
            break;
        }
        if is_uuid(&id) {
            let summary = Summary {
                project: parse_workspace_uris(&raw_uris),
                modified_at: modified_at.filter(|time| *time > 0),
            };
            summaries.rows.insert(id, summary);
        }
    }
    Some(summaries)
}

/// Copies bytes into memory that SQLite owns, as `sqlite3_deserialize` requires.
fn owned_data(bytes: &[u8]) -> Option<OwnedData> {
    // SAFETY: sqlite3_malloc64 returns a buffer of at least `len` bytes or null. It is filled
    // completely before OwnedData takes ownership, and SQLite frees it with sqlite3_free.
    unsafe {
        let ptr = rusqlite::ffi::sqlite3_malloc64(bytes.len() as u64) as *mut u8;
        let ptr = NonNull::new(ptr)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.as_ptr(), bytes.len());
        Some(OwnedData::from_raw_nonnull(ptr, bytes.len()))
    }
}

fn parse_workspace_uris(raw: &str) -> Option<String> {
    let uris: Vec<String> = serde_json::from_str(raw).ok()?;
    uris.iter().find_map(|uri| {
        let decoded = percent_decode(uri.strip_prefix("file://")?)?;
        // file:///C:/work decodes to /C:/work; the drive letter starts the Windows path.
        #[cfg(windows)]
        let decoded = match decoded.as_bytes() {
            [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => decoded[1..].to_owned(),
            _ => decoded,
        };
        project_path(PathBuf::from(decoded))
    })
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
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

fn provider_database(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let name = name.to_string_lossy().to_ascii_lowercase();
    [
        ".db",
        ".db-wal",
        ".db-shm",
        ".sqlite",
        ".sqlite-wal",
        ".sqlite-shm",
        ".sqlite3",
        ".sqlite3-wal",
        ".sqlite3-shm",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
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

fn rollout(path: &Path) -> Option<(String, bool)> {
    let name = path.file_name()?.to_str()?.strip_prefix("rollout-")?;
    let (stem, compressed) = match name.strip_suffix(".jsonl.zst") {
        Some(stem) => (stem, true),
        None => (name.strip_suffix(".jsonl")?, false),
    };
    let (timestamp, id) = stem.split_at_checked(20)?;
    let valid_timestamp = timestamp
        .bytes()
        .enumerate()
        .all(|(index, byte)| match index {
            4 | 7 | 13 | 16 | 19 => byte == b'-',
            10 => byte == b'T',
            _ => byte.is_ascii_digit(),
        });
    if !valid_timestamp || !is_uuid(id) {
        return None;
    }
    Some((id.to_owned(), compressed))
}

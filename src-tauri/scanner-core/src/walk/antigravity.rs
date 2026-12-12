//! Antigravity: conversation stores under `conversations/` and artifacts under `brain/<id>/`, labelled from the summary database.

use super::*;

impl Reader<'_> {
    pub(super) fn antigravity(
        &mut self,
        root: &sys::Handle,
    ) -> Result<(bool, Vec<Entry>), Cancelled> {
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
}

pub(super) fn antigravity_entry<'a>(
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

/// The conversation ID of a file in Antigravity's `conversations/` store: `<id>.pb`, or
/// `<id>.db` and its `-wal`, `-shm`, and `-journal` sidecars. Temporary files are ignored.
pub(super) fn conversation_file(name: &str) -> Option<&str> {
    let (id, extension) = name.split_once('.')?;
    (is_uuid(id) && matches!(extension, "pb" | "db" | "db-wal" | "db-shm" | "db-journal"))
        .then_some(id)
}

/// What Antigravity's summary database records for one conversation.
#[derive(Debug, Default)]
pub(super) struct Summary {
    project: Option<String>,
    /// The time of the conversation's last step, in seconds since the Unix epoch.
    modified_at: Option<i64>,
}

#[derive(Debug, Default)]
pub(super) struct Summaries {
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
pub(super) fn load_antigravity_summaries(root: &sys::Handle) -> Option<Summaries> {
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
pub(super) fn owned_data(bytes: &[u8]) -> Option<OwnedData> {
    // SAFETY: sqlite3_malloc64 returns a buffer of at least `len` bytes or null. It is filled
    // completely before OwnedData takes ownership, and SQLite frees it with sqlite3_free.
    unsafe {
        let ptr = rusqlite::ffi::sqlite3_malloc64(bytes.len() as u64) as *mut u8;
        let ptr = NonNull::new(ptr)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.as_ptr(), bytes.len());
        Some(OwnedData::from_raw_nonnull(ptr, bytes.len()))
    }
}

pub(super) fn parse_workspace_uris(raw: &str) -> Option<String> {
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

pub(super) fn percent_decode(input: &str) -> Option<String> {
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

pub(super) fn provider_database(path: &Path) -> bool {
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

//! Claude Code: transcripts, subagent folders and file backups, keyed by session ID.

use super::*;

impl Reader<'_> {
    /// Claude Code keeps one `projects/<folder>/<id>.jsonl` transcript per session, with
    /// subagent transcripts and tool results in `projects/<folder>/<id>/`, and file backups in
    /// `file-history/<id>/`. `<folder>` encodes the working directory; memory folders and other
    /// files beside the transcripts are not conversations and are not counted.
    pub(super) fn claude(&mut self, root: &sys::Handle) -> Result<(bool, Vec<Entry>), Cancelled> {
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
}

pub(super) fn claude_entry<'a>(
    entries: &'a mut BTreeMap<String, Entry>,
    id: &str,
) -> &'a mut Entry {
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
pub(super) struct ClaudeRecord {
    cwd: Option<PathBuf>,
}

/// The working directory of a Claude Code transcript: the first complete record within
/// CLAUDE_HEADER bytes that has a `cwd`. Early records (queue operations, snapshots) have none.
/// A transcript only grows by appending, so one still being written is read too, as long as
/// it is the same singly linked file and did not shrink.
pub(super) fn read_claude_project(
    parent: &sys::Handle,
    name: &OsStr,
    meta: &Meta,
) -> Option<String> {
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

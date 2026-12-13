//! Codex: rollouts under `sessions/` and `archived_sessions/`, labelled by the `cwd` of their first record.

use super::*;

impl Reader<'_> {
    pub(super) fn codex(&mut self, root: &sys::Handle) -> Result<(bool, Vec<Entry>), Cancelled> {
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
}

#[derive(Deserialize)]
pub(super) struct Record {
    #[serde(rename = "type")]
    kind: String,
    payload: SessionMeta,
}

#[derive(Deserialize)]
pub(super) struct SessionMeta {
    cwd: PathBuf,
}

/// The project from a plain rollout's first record, read up to MAX_HEADER bytes.
pub(super) fn read_project(parent: &sys::Handle, name: &OsStr, meta: &Meta) -> Option<String> {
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

pub(super) fn rollout(path: &Path) -> Option<(String, bool)> {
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

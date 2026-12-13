//! Gemini CLI, read-only: one JSON file per saved session, by project hash.
//!
//! Layout from the official docs (`~/.gemini/tmp/<project_hash>/chats/`) and a third-party
//! description of file names (`session-<date>T<time>-<id>.json`); not yet checked against a
//! real profile (docs/research.md, "Candidate providers"). Files are measured from metadata only: AgentTrim never
//! opens them, so no message content is read. The project hash cannot be turned back into a
//! path, so every session is Unassigned.

use super::*;

impl Reader<'_> {
    pub(super) fn gemini(&mut self, root: &sys::Handle) -> Result<(bool, Vec<Entry>), Cancelled> {
        let mut entries = Vec::new();
        for (hash, meta) in self.children(root)? {
            let Some(name) = hash.to_str().filter(|name| project_hash(name)) else {
                continue;
            };
            let scope = Path::new(name);
            if self.excluded(scope) || !self.plain_dir(&meta) {
                continue;
            }
            let project = match sys::open_dir(root, &hash) {
                Ok(dir) => dir,
                Err(code) => {
                    self.issue(code);
                    continue;
                }
            };
            let scope = scope.join("chats");
            if self.excluded(&scope) {
                continue;
            }
            let Some(chats) = self.directory(&project, "chats", true) else {
                continue;
            };
            for (file, meta) in self.children(&chats)? {
                let Some(id) = file
                    .to_str()
                    .and_then(|text| text.strip_suffix(".json"))
                    .filter(|stem| session_name(stem))
                else {
                    continue;
                };
                let path = scope.join(&file);
                if self.excluded(&path) {
                    continue;
                }
                match meta.kind {
                    Kind::File => {}
                    Kind::Link => {
                        self.issue("skippedLinkOrMount");
                        continue;
                    }
                    _ => continue,
                }
                let mut entry = Entry {
                    provider: Provider::Gemini,
                    conversation_id: id.to_owned(),
                    project: None,
                    bytes: 0,
                    modified_at: None,
                    paths: vec![path.to_string_lossy().into_owned()],
                    archived: None,
                    mapping: Mapping::ProviderUnverified,
                };
                measure(&mut entry, &meta);
                entries.push(entry);
            }
        }
        // The folder exists and was read; an empty one is a valid, empty source.
        Ok((true, entries))
    }
}

/// A project folder name: a hexadecimal hash of 16 to 128 digits.
fn project_hash(name: &str) -> bool {
    (16..=128).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A session file stem: `session-` followed by letters, digits, `-`, `_` or `T`.
fn session_name(stem: &str) -> bool {
    stem.strip_prefix("session-").is_some_and(|rest| {
        !rest.is_empty()
            && rest.len() <= 128
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    })
}

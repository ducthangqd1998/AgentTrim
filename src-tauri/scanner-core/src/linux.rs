use super::{Cancelled, Coverage, Entry, Inventory, Mapping, Provider, Source};
use rusqlite::{Connection, OpenFlags};
use rustix::{
    fd::{AsRawFd, OwnedFd},
    fs::{self, Dir, FileType, Mode, OFlags, ResolveFlags, Stat},
    io::Errno,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsStr,
    fs::File,
    io::{BufRead, BufReader, Read},
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_DEPTH: usize = 64;
const MAX_ENTRIES: usize = 100_000;
const MAX_HEADER: usize = 64 * 1024;

pub(super) fn scan(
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
        let (recognized, entries) = match open_root(&source.root) {
            Ok(root) => match source.provider {
                Provider::Codex => reader.codex(&root)?,
                Provider::Antigravity => reader.antigravity(&root)?,
            },
            Err(err) => {
                reader.issue(error_code(err));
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
            issues: reader.issues,
        });
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err(Cancelled);
    }
    Ok(inventory)
}

fn open_root(path: &Path) -> rustix::io::Result<OwnedFd> {
    let rel = path.strip_prefix("/").map_err(|_| Errno::INVAL)?;
    if rel.components().count() < 2
        || rel
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(Errno::INVAL);
    }
    let host_root = fs::open(
        "/",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let parent = fs::openat2(
        host_root,
        rel.parent().ok_or(Errno::INVAL)?,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
    )?;
    open_inside(
        &parent,
        Path::new(rel.file_name().ok_or(Errno::INVAL)?),
        OFlags::PATH | OFlags::DIRECTORY,
    )
}

fn open_inside(root: &OwnedFd, path: &Path, flags: OFlags) -> rustix::io::Result<OwnedFd> {
    fs::openat2(
        root,
        path,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )
}

fn error_code(error: Errno) -> &'static str {
    match error {
        Errno::NOENT => "missingPath",
        Errno::ACCESS | Errno::PERM => "permissionDenied",
        Errno::LOOP | Errno::XDEV => "skippedLinkOrMount",
        Errno::NOSYS | Errno::INVAL => "unsafeOrUnsupportedRoot",
        _ => "ioError",
    }
}

struct Reader<'a> {
    source: &'a Source,
    seen: usize,
    issues: BTreeMap<&'static str, usize>,
    cancelled: &'a AtomicBool,
    last_notice: Instant,
    notify: &'a mut dyn FnMut(Provider, usize),
}

impl Reader<'_> {
    fn issue(&mut self, code: &'static str) {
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
            || path.file_name().is_some_and(|name| {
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

    fn directory(&mut self, root: &OwnedFd, path: &Path, optional: bool) -> Option<Dir> {
        match open_inside(root, path, OFlags::RDONLY | OFlags::DIRECTORY).and_then(Dir::new) {
            Ok(dir) => Some(dir),
            Err(Errno::NOENT) if optional => None,
            Err(error) => {
                self.issue(error_code(error));
                None
            }
        }
    }

    fn walk(
        &mut self,
        root: &OwnedFd,
        path: &Path,
        dir: Dir,
        depth: usize,
        file: &mut impl FnMut(&mut Self, PathBuf, OwnedFd, Stat),
    ) -> Result<(), Cancelled> {
        for item in dir {
            let name = match item {
                Ok(entry) => OsStr::from_bytes(entry.file_name().to_bytes()).to_owned(),
                Err(error) => {
                    self.issue(error_code(error));
                    break;
                }
            };
            if name == "." || name == ".." {
                continue;
            }
            if !self.visit()? {
                break;
            }
            let path = path.join(name);
            if self.excluded(&path) {
                continue;
            }
            let handle = match open_inside(root, &path, OFlags::PATH) {
                Ok(fd) => fd,
                Err(error) => {
                    self.issue(error_code(error));
                    continue;
                }
            };
            let stat = match fs::fstat(&handle) {
                Ok(stat) => stat,
                Err(error) => {
                    self.issue(error_code(error));
                    continue;
                }
            };
            match FileType::from_raw_mode(stat.st_mode) {
                FileType::Directory if depth < MAX_DEPTH => {
                    if let Some(child) = self.directory(root, &path, false) {
                        self.walk(root, &path, child, depth + 1, file)?;
                    }
                }
                FileType::Directory => self.issue("depthLimit"),
                FileType::RegularFile => file(self, path, handle, stat),
                _ => self.issue("skippedSpecialFile"),
            }
        }
        Ok(())
    }

    fn codex(&mut self, root: &OwnedFd) -> Result<(bool, Vec<Entry>), Cancelled> {
        let mut recognized = false;
        let mut entries = BTreeMap::<PathBuf, Entry>::new();
        for (leaf, archived) in [("sessions", false), ("archived_sessions", true)] {
            let scope = Path::new(leaf);
            let Some(dir) = self.directory(root, scope, true) else {
                continue;
            };
            recognized = true;
            if self.excluded(scope) {
                continue;
            }
            self.walk(root, scope, dir, 1, &mut |reader, path, fd, stat| {
                let Some((id, compressed)) = rollout(&path) else {
                    return;
                };
                let key = if compressed {
                    path.with_extension("")
                } else {
                    path.clone()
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
                add_file(entry, &path, &stat);
                if !compressed {
                    entry.project = read_project(&fd, &stat);
                    entry.mapping = if entry.project.is_some() {
                        Mapping::Recorded
                    } else {
                        Mapping::NoMetadata
                    };
                    if entry.project.is_none() {
                        reader.issue("unavailableProjectMetadata");
                    }
                }
            })?;
        }
        for entry in entries.values_mut() {
            entry.paths.sort();
        }
        Ok((recognized, entries.into_values().collect()))
    }

    fn antigravity(&mut self, root: &OwnedFd) -> Result<(bool, Vec<Entry>), Cancelled> {
        let scope = Path::new("brain");
        let Some(dir) = self.directory(root, scope, true) else {
            return Ok((false, Vec::new()));
        };
        let mut entries = Vec::new();
        if self.excluded(scope) {
            return Ok((true, entries));
        }
        let projects = load_antigravity_projects(root, &self.source.root);
        for child in dir {
            let child = match child {
                Ok(child) => child,
                Err(error) => {
                    self.issue(error_code(error));
                    break;
                }
            };
            let name = child.file_name().to_bytes();
            if name == b"." || name == b".." {
                continue;
            }
            if !self.visit()? {
                break;
            }
            let Ok(id) = std::str::from_utf8(name) else {
                continue;
            };
            if !is_uuid(id) {
                continue;
            }
            let path = scope.join(id);
            if self.excluded(&path) {
                continue;
            }
            let Some(dir) = self.directory(root, &path, false) else {
                continue;
            };
            let project = projects.get(id).cloned();
            let mapping = if project.is_some() {
                Mapping::Recorded
            } else {
                Mapping::ProviderUnverified
            };
            let mut entry = Entry {
                provider: Provider::Antigravity,
                conversation_id: id.to_owned(),
                project,
                bytes: 0,
                modified_at: None,
                paths: vec![path.to_string_lossy().into_owned()],
                archived: None,
                mapping,
            };
            self.walk(root, &path, dir, 2, &mut |_, path, _, stat| {
                if !provider_database(&path) {
                    measure(&mut entry, &stat);
                }
            })?;
            entries.push(entry);
        }
        Ok((true, entries))
    }
}

fn load_antigravity_projects(root: &OwnedFd, root_path: &Path) -> HashMap<String, String> {
    let db_name = Path::new("conversation_summaries.db");
    let Ok(handle) = open_inside(root, db_name, OFlags::PATH) else {
        return HashMap::new();
    };
    let Ok(stat) = fs::fstat(&handle) else {
        return HashMap::new();
    };
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile || stat.st_nlink != 1 {
        return HashMap::new();
    }
    let db_path = root_path.join(db_name);
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(&db_path, flags).or_else(|_| {
        let mut uri = String::from("file:");
        uri.push_str(&db_path.to_string_lossy());
        uri.push_str("?mode=ro&immutable=1");
        Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI)
    });
    let Ok(conn) = conn else {
        return HashMap::new();
    };
    let _ = conn.busy_timeout(Duration::from_millis(250));
    let Ok(mut stmt) =
        conn.prepare("SELECT conversation_id, workspace_uris FROM conversation_summaries")
    else {
        return HashMap::new();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for row in rows.flatten() {
        let (id, raw_uris) = row;
        if !is_uuid(&id) {
            continue;
        }
        if let Some(project) = parse_workspace_uris(&raw_uris) {
            map.insert(id, project);
        }
    }
    map
}

fn parse_workspace_uris(raw: &str) -> Option<String> {
    let uris: Vec<String> = serde_json::from_str(raw).ok()?;
    for uri in uris {
        let Some(encoded) = uri.strip_prefix("file://") else {
            continue;
        };
        let decoded = percent_decode(encoded)?;
        let path = PathBuf::from(&decoded);
        if !path.is_absolute()
            || path.as_os_str().len() > 4096
            || path.components().any(|part| part == Component::ParentDir)
        {
            continue;
        }
        return Some(
            path.components()
                .collect::<PathBuf>()
                .to_string_lossy()
                .into_owned(),
        );
    }
    None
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

fn measure(entry: &mut Entry, stat: &Stat) {
    entry.bytes = entry.bytes.saturating_add(stat.st_size.max(0) as u64);
    entry.modified_at = Some(
        entry
            .modified_at
            .map_or(stat.st_mtime, |value| value.max(stat.st_mtime)),
    );
}

fn add_file(entry: &mut Entry, path: &Path, stat: &Stat) {
    measure(entry, stat);
    entry.paths.push(path.to_string_lossy().into_owned());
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

fn read_project(handle: &OwnedFd, expected: &Stat) -> Option<String> {
    if expected.st_nlink != 1 {
        return None;
    }
    // Reopen the validated O_PATH descriptor, so a renamed path cannot substitute another inode.
    let file = File::open(format!("/proc/self/fd/{}", handle.as_raw_fd())).ok()?;
    let before = fs::fstat(&file).ok()?;
    if before.st_nlink != 1 || before.st_dev != expected.st_dev || before.st_ino != expected.st_ino
    {
        return None;
    }
    let mut prefix = Vec::new();
    BufReader::new((&file).take(MAX_HEADER as u64))
        .read_until(b'\n', &mut prefix)
        .ok()?;
    if prefix.last() != Some(&b'\n') {
        return None;
    }
    let after = fs::fstat(&file).ok()?;
    if after.st_size != before.st_size
        || after.st_mtime != before.st_mtime
        || after.st_mtime_nsec != before.st_mtime_nsec
        || after.st_nlink != 1
    {
        return None;
    }
    let record: Record = serde_json::from_slice(&prefix).ok()?;
    let cwd = record.payload.cwd;
    if record.kind != "session_meta"
        || !cwd.is_absolute()
        || cwd.as_os_str().len() > 4096
        || cwd.components().any(|part| part == Component::ParentDir)
    {
        return None;
    }
    Some(
        cwd.components()
            .collect::<PathBuf>()
            .to_string_lossy()
            .into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_renamed_rollout_cannot_redirect_the_header_read() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let relative = Path::new("original.jsonl");
        let original = root.path().join(relative);
        let other = outside.path().join(relative);
        std::fs::write(
            &original,
            b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/work/approved\"}}\n",
        )
        .unwrap();
        std::fs::write(
            &other,
            b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/work/outside\"}}\n",
        )
        .unwrap();
        let parent = open_root(root.path()).unwrap();
        let handle = open_inside(&parent, relative, OFlags::PATH).unwrap();
        let stat = fs::fstat(&handle).unwrap();
        std::fs::rename(&original, root.path().join("renamed.jsonl")).unwrap();
        symlink(&other, &original).unwrap();
        assert_eq!(
            read_project(&handle, &stat).as_deref(),
            Some("/work/approved")
        );
        assert!(open_inside(&parent, relative, OFlags::PATH).is_err());
    }
}

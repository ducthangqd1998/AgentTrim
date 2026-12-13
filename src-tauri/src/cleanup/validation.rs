//! Checks that a cleanup acts only on what the scan saw, inside the source root, and never on an excluded path.

use super::*;

/// The excluded path that acting on `entry` would reach, if any. Paths are compared by
/// component, so an exclusion of `a/excluded` does not cover `a/excluded-old`. An exclusion
/// inside one of the entry's folders counts: moving the folder would carry it along.
pub(crate) fn protected_path<'a>(entry: &Entry, exclusions: &'a [PathBuf]) -> Option<&'a Path> {
    entry.paths.iter().find_map(|relative| {
        let relative = Path::new(relative);
        exclusions
            .iter()
            .find(|excluded| excluded.starts_with(relative) || relative.starts_with(excluded))
            .map(PathBuf::as_path)
    })
}

pub(super) fn excluded_reason(path: &Path) -> String {
    format!(
        "Kept: it contains the excluded path {}. Remove the exclusion to delete it.",
        path.display()
    )
}

/// A path from the snapshot, checked to stay inside the source root. The scanner never
/// follows links, so a folder on the way that is now a link was swapped in after the scan:
/// following it could reach files outside the source folder.
pub(super) fn inside(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = Path::new(relative);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("The storage path is not inside the source folder.".into());
    }
    let mut path = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if parts.peek().is_some()
            && fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink())
        {
            return Err("A folder changed since the scan. Scan again.".into());
        }
    }
    Ok(path)
}

/// Fails when nothing of the entry is left, as after an earlier cleanup, or when any of its
/// files changed after the scan began: the conversation may be in use again, and the age and
/// grace period that selected it no longer hold.
pub(super) fn unchanged(root: &Path, entry: &Entry, scanned_at: i64) -> Result<(), String> {
    let mut present = false;
    for relative in &entry.paths {
        let path = inside(root, relative)?;
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        present = true;
        if newest(&path, &meta, &mut 0).is_some_and(|time| time > scanned_at) {
            return Err("This conversation changed since the scan. Scan again.".into());
        }
    }
    if present {
        Ok(())
    } else {
        Err("This conversation is already gone. Scan again.".into())
    }
}

/// The latest modification time under a path, in seconds, without following links. Stops
/// after `MAX_CHECKED` items, which keeps the check bounded on unexpectedly large folders.
pub(super) fn newest(path: &Path, meta: &fs::Metadata, seen: &mut usize) -> Option<i64> {
    const MAX_CHECKED: usize = 100_000;
    *seen += 1;
    let own = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|time| time.as_secs() as i64);
    if !meta.is_dir() {
        return own;
    }
    let mut latest = own;
    for item in fs::read_dir(path).into_iter().flatten().flatten() {
        if *seen >= MAX_CHECKED {
            break;
        }
        let Ok(child) = item.metadata() else { continue };
        latest = latest.max(newest(&item.path(), &child, seen));
    }
    latest
}

/// Whether a path is under a top-level folder. Snapshot paths use the platform separator.
pub(super) fn in_scope(relative: &str, scope: &str) -> bool {
    Path::new(relative).starts_with(scope)
}

/// Paths that AgentTrim moves into the backup folder itself instead of copying first:
/// Antigravity `brain/` folders, and every Claude Code path.
pub(super) fn moved(provider: Provider, relative: &str) -> bool {
    match provider {
        Provider::Codex => false,
        Provider::Antigravity => in_scope(relative, "brain"),
        Provider::Claude => true,
        Provider::Gemini => false,
    }
}

/// Confirms that the provider removed the entry's files under the given top-level folders.
pub(super) fn gone(root: &Path, entry: &Entry, scopes: &[&str]) -> Result<(), String> {
    for relative in &entry.paths {
        if !scopes.iter().any(|scope| in_scope(relative, scope)) {
            continue;
        }
        if fs::symlink_metadata(inside(root, relative)?).is_ok() {
            return Err(
                "The provider kept this conversation. It may be open; close it and try again."
                    .into(),
            );
        }
    }
    Ok(())
}

pub(crate) fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

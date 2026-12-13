//! The backup folder: files hard-linked or copied before a provider deletes them, and paths AgentTrim moves aside itself.

use super::*;

pub(super) fn backup_folder(data_dir: &Path) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let path = data_dir.join(format!("AgentTrim backup {stamp}"));
    fs::create_dir_all(&path).map_err(|_| crate::error::BACKUP_FOLDER_FAILED.to_owned())?;
    Ok(path)
}

pub(super) fn has_files(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|items| {
        items.flatten().any(|item| {
            item.file_type().is_ok_and(|kind| {
                if kind.is_dir() {
                    has_files(&item.path())
                } else {
                    true
                }
            })
        })
    })
}

/// Hard-links (or copies) the files a provider will delete into the backup folder, keeping
/// their path relative to the source root. Moved paths are handled later, by `move_aside`.
pub(super) fn back_up(
    root: &Path,
    staging: &Path,
    entry: &Entry,
    provider: Provider,
) -> Result<(), String> {
    for relative in &entry.paths {
        if moved(provider, relative) {
            continue;
        }
        let source = inside(root, relative)?;
        let meta = fs::symlink_metadata(&source)
            .map_err(|_| "A file changed since the scan. Scan again.".to_owned())?;
        if !meta.file_type().is_file() {
            return Err("A file changed since the scan. Scan again.".into());
        }
        let target = staging.join(folder_name(provider)).join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("Backup failed: {error}"))?;
        }
        if fs::hard_link(&source, &target).is_err() {
            fs::copy(&source, &target).map_err(|error| format!("Backup failed: {error}"))?;
        }
    }
    Ok(())
}

pub(super) fn folder_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Codex => "codex",
        Provider::Antigravity => "antigravity",
        Provider::Claude => "claude",
        Provider::Gemini => "gemini",
    }
}

/// Moves the entry's paths that `select` picks into the backup folder, in snapshot order with
/// files first: for Claude Code, the transcript goes before the folders that belong to it, so
/// a partial move never leaves a transcript without its subagents. A path already gone is
/// skipped. A path on another volume goes to the Trash directly.
pub(super) fn move_aside(
    root: &Path,
    staging: &Path,
    entry: &Entry,
    provider: Provider,
    select: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for relative in entry.paths.iter().filter(|path| select(path)) {
        let source = inside(root, relative)?;
        match fs::symlink_metadata(&source) {
            Ok(meta) if meta.is_file() => files.push((relative, source)),
            Ok(meta) if meta.is_dir() => dirs.push((relative, source)),
            Ok(_) => return Err("Files changed since the scan. Scan again.".into()),
            Err(_) => {}
        }
    }
    for (relative, source) in files.into_iter().chain(dirs) {
        let target = staging.join(folder_name(provider)).join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("Backup failed: {error}"))?;
        }
        if fs::rename(&source, &target).is_err() {
            trash::delete(&source)
                .map_err(|error| format!("Could not move files to the Trash: {error}"))?;
        }
    }
    Ok(())
}

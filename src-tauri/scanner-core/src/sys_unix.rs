//! Confined filesystem access on Linux and macOS.
//!
//! Every open is relative to an already validated directory descriptor and names a single
//! component that comes from `readdir` or from a fixed provider layout, so a path can never
//! leave the source root. Links are never followed, and a child on another filesystem is
//! skipped. Linux enforces this in the kernel with `openat2` (`RESOLVE_BENEATH`,
//! `RESOLVE_NO_SYMLINKS`, `RESOLVE_NO_XDEV`), which also catches bind mounts. macOS uses
//! `O_NOFOLLOW` and compares the device of each child with its parent.

use super::walk::{Code, Kind, Meta};
use rustix::{
    fd::OwnedFd,
    fs::{self, Dir, FileType, Mode, OFlags, Stat},
    io::Errno,
};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    os::unix::ffi::OsStrExt,
    path::{Component, Path},
};

/// An open directory inside the source root.
pub(crate) struct Handle {
    fd: OwnedFd,
    /// Compared against each child on macOS; on Linux openat2 refuses mount crossings itself.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    dev: u64,
}

pub(crate) fn code(error: Errno) -> Code {
    match error {
        Errno::NOENT | Errno::NOTDIR => "missingPath",
        Errno::ACCESS | Errno::PERM => "permissionDenied",
        Errno::LOOP | Errno::XDEV => "skippedLinkOrMount",
        Errno::NOSYS | Errno::INVAL => "unsafeOrUnsupportedRoot",
        _ => "ioError",
    }
}

fn meta(st: &Stat) -> Meta {
    // Field widths differ between Linux and macOS, so widen explicitly.
    #[allow(clippy::unnecessary_cast)]
    let (mode, dev, ino, nlink, size, mtime, nsec) = (
        st.st_mode as u32,
        st.st_dev as u64,
        st.st_ino as u64,
        st.st_nlink as u64,
        st.st_size as i64,
        st.st_mtime as i64,
        st.st_mtime_nsec as i64,
    );
    Meta {
        kind: match FileType::from_raw_mode(mode as _) {
            FileType::Directory => Kind::Dir,
            FileType::RegularFile => Kind::File,
            FileType::Symlink => Kind::Link,
            _ => Kind::Other,
        },
        len: size.max(0) as u64,
        mtime: Some(mtime),
        stamp: i128::from(mtime) * 1_000_000_000 + i128::from(nsec),
        links: Some(nlink),
        id: (dev, ino),
    }
}

/// Opens `name` inside `parent` without following links or leaving the parent's filesystem.
fn open_child(parent: &Handle, name: &OsStr, flags: OFlags) -> Result<OwnedFd, Errno> {
    if name.is_empty() || name.as_bytes().contains(&b'/') || name == "." || name == ".." {
        return Err(Errno::INVAL);
    }
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::ResolveFlags;
        fs::openat2(
            &parent.fd,
            name,
            flags | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )
    }
    #[cfg(target_os = "macos")]
    {
        let fd = fs::openat(
            &parent.fd,
            name,
            flags | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| link_error(parent, name, error))?;
        if fs::fstat(&fd)?.st_dev as u64 != parent.dev {
            return Err(Errno::XDEV);
        }
        Ok(fd)
    }
}

/// Opens an absolute root path, refusing a link in any component.
pub(crate) fn open_root(path: &Path) -> Result<Handle, Code> {
    let rel = path
        .strip_prefix("/")
        .map_err(|_| "unsafeOrUnsupportedRoot")?;
    let parts: Vec<&OsStr> = rel
        .components()
        .map(|part| match part {
            Component::Normal(name) => Ok(name),
            _ => Err("unsafeOrUnsupportedRoot"),
        })
        .collect::<Result<_, _>>()?;
    if parts.len() < 2 {
        return Err("unsafeOrUnsupportedRoot");
    }
    // Ancestors may be search-only (for example a 0711 home), so Linux walks them with O_PATH.
    #[cfg(target_os = "linux")]
    let walk_flags = OFlags::PATH | OFlags::DIRECTORY;
    #[cfg(target_os = "macos")]
    let walk_flags = OFlags::RDONLY | OFlags::DIRECTORY;
    let fd = fs::open("/", walk_flags | OFlags::CLOEXEC, Mode::empty()).map_err(code)?;
    let mut dir = Handle {
        dev: fs::fstat(&fd).map_err(code)?.st_dev as u64,
        fd,
    };
    for (index, name) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        let flags = if last {
            OFlags::RDONLY | OFlags::DIRECTORY
        } else {
            walk_flags
        };
        // The root path itself may cross mounts (for example a separate /home), so only the
        // link check applies here. Inside the root, open_child also refuses mount crossings.
        let fd = open_root_part(&dir, name, flags).map_err(code)?;
        dir = Handle {
            dev: fs::fstat(&fd).map_err(code)?.st_dev as u64,
            fd,
        };
    }
    Ok(dir)
}

fn open_root_part(parent: &Handle, name: &OsStr, flags: OFlags) -> Result<OwnedFd, Errno> {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::ResolveFlags;
        fs::openat2(
            &parent.fd,
            name,
            flags | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
        )
    }
    #[cfg(target_os = "macos")]
    {
        fs::openat(
            &parent.fd,
            name,
            flags | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| link_error(parent, name, error))
    }
}

/// macOS reports ENOTDIR, not ELOOP, when `O_NOFOLLOW | O_DIRECTORY` meets a symbolic link.
#[cfg(target_os = "macos")]
fn link_error(parent: &Handle, name: &OsStr, error: Errno) -> Errno {
    let link = error == Errno::NOTDIR
        && fs::statat(&parent.fd, name, fs::AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|st| FileType::from_raw_mode(st.st_mode as _) == FileType::Symlink);
    if link { Errno::LOOP } else { error }
}

pub(crate) fn open_dir(parent: &Handle, name: &OsStr) -> Result<Handle, Code> {
    let fd = open_child(parent, name, OFlags::RDONLY | OFlags::DIRECTORY).map_err(code)?;
    Ok(Handle {
        dev: fs::fstat(&fd).map_err(code)?.st_dev as u64,
        fd,
    })
}

/// Metadata of one child, without following a link.
pub(crate) fn stat(parent: &Handle, name: &OsStr) -> Result<Meta, Code> {
    #[cfg(target_os = "linux")]
    {
        // O_PATH opens nothing for reading and lets openat2 refuse links and mounts.
        let fd = open_child(parent, name, OFlags::PATH).map_err(code)?;
        Ok(meta(&fs::fstat(&fd).map_err(code)?))
    }
    #[cfg(target_os = "macos")]
    {
        if name.is_empty() || name.as_bytes().contains(&b'/') {
            return Err("unsafeOrUnsupportedRoot");
        }
        let st = fs::statat(&parent.fd, name, fs::AtFlags::SYMLINK_NOFOLLOW).map_err(code)?;
        let meta = meta(&st);
        if meta.kind != Kind::Link && meta.id.0 != parent.dev {
            return Err("skippedLinkOrMount");
        }
        Ok(meta)
    }
}

pub(crate) struct List<'a> {
    parent: &'a Handle,
    dir: Dir,
}

pub(crate) fn list(dir: &Handle) -> Result<List<'_>, Code> {
    Ok(List {
        parent: dir,
        dir: Dir::read_from(&dir.fd).map_err(code)?,
    })
}

impl Iterator for List<'_> {
    type Item = Result<(OsString, Result<Meta, Code>), Code>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let entry = match self.dir.next()? {
                Ok(entry) => entry,
                Err(error) => return Some(Err(code(error))),
            };
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name == "." || name == ".." {
                continue;
            }
            return Some(Ok((name.to_owned(), stat(self.parent, name))));
        }
    }
}

/// Opens a regular, singly linked file for reading, but only if it is still the inode that
/// `expected` describes. O_NONBLOCK keeps a file swapped for a FIFO from blocking the scan.
pub(crate) fn open_file(parent: &Handle, name: &OsStr, expected: &Meta) -> Option<File> {
    let fd = open_child(
        parent,
        name,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY,
    )
    .ok()?;
    let actual = meta(&fs::fstat(&fd).ok()?);
    (actual.kind == Kind::File && actual.id == expected.id && actual.links == Some(1))
        .then(|| File::from(fd))
}

pub(crate) fn file_meta(file: &File) -> Option<Meta> {
    Some(meta(&fs::fstat(file).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn root() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        // macOS temp paths start with the /var link, which open_root refuses by design.
        let real = std::fs::canonicalize(dir.path()).unwrap();
        (dir, real)
    }

    #[test]
    fn a_swapped_file_is_not_read() {
        let (_guard, path) = root();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(path.join("a.jsonl"), b"inside\n").unwrap();
        std::fs::write(outside.path().join("b.jsonl"), b"outside\n").unwrap();
        let dir = open_root(&path).unwrap();
        let name = OsStr::new("a.jsonl");
        let expected = stat(&dir, name).unwrap();
        // Replaced by a link: never followed.
        std::fs::rename(path.join("a.jsonl"), path.join("moved.jsonl")).unwrap();
        symlink(outside.path().join("b.jsonl"), path.join("a.jsonl")).unwrap();
        assert!(open_file(&dir, name, &expected).is_none());
        // Replaced by another regular file: a different inode is refused.
        std::fs::remove_file(path.join("a.jsonl")).unwrap();
        std::fs::write(path.join("a.jsonl"), b"other\n").unwrap();
        assert!(open_file(&dir, name, &expected).is_none());
    }

    #[test]
    fn a_root_behind_a_link_is_refused() {
        let (_guard, path) = root();
        std::fs::create_dir(path.join("real")).unwrap();
        symlink(path.join("real"), path.join("alias")).unwrap();
        assert_eq!(
            open_root(&path.join("alias")).err(),
            Some("skippedLinkOrMount")
        );
        assert!(open_root(&path.join("real")).is_ok());
    }
}

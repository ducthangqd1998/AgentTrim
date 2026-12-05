//! Confined filesystem access on Windows.
//!
//! Every open goes through `NtCreateFile` relative to an already validated directory handle
//! and names a single component from directory enumeration or a fixed provider layout, so a
//! path can never leave the source root. `FILE_OPEN_REPARSE_POINT` opens a symbolic link,
//! junction, or mount point itself instead of its target, and such objects are skipped. A
//! child on another volume is skipped as well. Enumeration returns size, time, and
//! attributes for every entry, so files are only opened to read a header.

use super::walk::{Code, Kind, Meta};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    mem::{offset_of, size_of},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    },
    path::{Component, Path, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT,
            FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
        },
    },
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_DIRECTORY, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES,
            ERROR_PATH_NOT_FOUND, FILETIME, GetLastError, INVALID_HANDLE_VALUE,
            OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DEVICE,
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY,
            FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, FILE_TRAVERSE, FileIdBothDirectoryInfo,
            FileIdBothDirectoryRestartInfo, GetFileInformationByHandle,
            GetFileInformationByHandleEx, OPEN_EXISTING, SYNCHRONIZE,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

/// An open directory inside the source root.
pub(crate) struct Handle {
    handle: OwnedHandle,
    volume: u64,
}

fn code(error: u32) -> Code {
    match error {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_DIRECTORY => "missingPath",
        ERROR_ACCESS_DENIED => "permissionDenied",
        _ => "ioError",
    }
}

/// FILETIME ticks are 100 ns since 1601-01-01.
fn unix_seconds(ticks: i64) -> i64 {
    ticks.div_euclid(10_000_000) - 11_644_473_600
}

fn kind(attributes: u32) -> Kind {
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        Kind::Link
    } else if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        Kind::Dir
    } else if attributes & FILE_ATTRIBUTE_DEVICE != 0 {
        Kind::Other
    } else {
        Kind::File
    }
}

fn info(handle: RawHandle) -> Result<Meta, Code> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `handle` is open for the duration of the call and `info` is a valid out buffer.
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(code(unsafe { GetLastError() }));
    }
    let FILETIME {
        dwLowDateTime: low,
        dwHighDateTime: high,
    } = info.ftLastWriteTime;
    let ticks = ((u64::from(high) << 32) | u64::from(low)) as i64;
    Ok(Meta {
        kind: kind(info.dwFileAttributes),
        len: (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
        mtime: Some(unix_seconds(ticks)),
        stamp: i128::from(ticks),
        links: Some(u64::from(info.nNumberOfLinks)),
        id: (
            u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        ),
    })
}

/// Opens one component relative to `parent`. A reparse point is opened itself, never followed.
fn nt_open(parent: &Handle, name: &OsStr, access: u32, options: u32) -> Result<OwnedHandle, Code> {
    let wide: Vec<u16> = name.encode_wide().collect();
    // One component only: no separators, no stream names, no relative parts.
    if wide.is_empty()
        || name == "."
        || name == ".."
        || wide.iter().any(|&c| {
            c == u16::from(b'\\') || c == u16::from(b'/') || c == u16::from(b':') || c == 0
        })
    {
        return Err("unsafeOrUnsupportedRoot");
    }
    let bytes = u16::try_from(wide.len() * 2).map_err(|_| "ioError")?;
    let object_name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_ptr() as *mut u16,
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.handle.as_raw_handle(),
        ObjectName: &object_name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut handle = null_mut();
    // SAFETY: every pointer refers to a live local for the duration of the call.
    let status = unsafe {
        let mut io: IO_STATUS_BLOCK = std::mem::zeroed();
        NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &attributes,
            &mut io,
            null(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_OPEN,
            options
                | FILE_OPEN_REPARSE_POINT
                | FILE_SYNCHRONOUS_IO_NONALERT
                | FILE_OPEN_FOR_BACKUP_INTENT,
            null(),
            0,
        )
    };
    if status < 0 {
        return Err(code(unsafe { RtlNtStatusToDosError(status) }));
    }
    // SAFETY: NtCreateFile succeeded, so `handle` is a new handle that we own.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn directory(parent: &Handle, name: &OsStr) -> Result<Handle, Code> {
    let handle = nt_open(
        parent,
        name,
        FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
        FILE_DIRECTORY_FILE,
    )?;
    let meta = info(handle.as_raw_handle())?;
    if meta.kind == Kind::Link || meta.id.0 != parent.volume {
        return Err("skippedLinkOrMount");
    }
    Ok(Handle {
        handle,
        volume: meta.id.0,
    })
}

/// Opens an absolute local path such as `C:\Users\me\.codex`, refusing a reparse point in any
/// component. Network and device paths are not supported.
pub(crate) fn open_root(path: &Path) -> Result<Handle, Code> {
    let mut parts = path.components();
    let drive = match parts.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return Err("unsafeOrUnsupportedRoot"),
        },
        _ => return Err("unsafeOrUnsupportedRoot"),
    };
    if parts.next() != Some(Component::RootDir) {
        return Err("unsafeOrUnsupportedRoot");
    }
    let names: Vec<&OsStr> = parts
        .map(|part| match part {
            Component::Normal(name) => Ok(name),
            _ => Err("unsafeOrUnsupportedRoot"),
        })
        .collect::<Result<_, _>>()?;
    if names.len() < 2 {
        return Err("unsafeOrUnsupportedRoot");
    }
    let volume_root: Vec<u16> = format!("{}:\\", drive as char)
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: `volume_root` is NUL-terminated and outlives the call.
    let raw = unsafe {
        CreateFileW(
            volume_root.as_ptr(),
            FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(code(unsafe { GetLastError() }));
    }
    // SAFETY: CreateFileW succeeded, so `raw` is a new handle that we own.
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut dir = Handle {
        volume: info(handle.as_raw_handle())?.id.0,
        handle,
    };
    for name in names {
        // The root path itself may cross volumes; only reparse points are refused here.
        let handle = nt_open(
            &dir,
            name,
            FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
            FILE_DIRECTORY_FILE,
        )?;
        let meta = info(handle.as_raw_handle())?;
        if meta.kind == Kind::Link {
            return Err("skippedLinkOrMount");
        }
        dir = Handle {
            handle,
            volume: meta.id.0,
        };
    }
    Ok(dir)
}

pub(crate) fn open_dir(parent: &Handle, name: &OsStr) -> Result<Handle, Code> {
    directory(parent, name)
}

pub(crate) fn stat(parent: &Handle, name: &OsStr) -> Result<Meta, Code> {
    let handle = nt_open(parent, name, FILE_READ_ATTRIBUTES, 0)?;
    let meta = info(handle.as_raw_handle())?;
    if meta.kind != Kind::Link && meta.id.0 != parent.volume {
        return Err("skippedLinkOrMount");
    }
    Ok(meta)
}

/// Directory entries with their metadata, read in 64 KiB batches.
pub(crate) struct List<'a> {
    dir: &'a Handle,
    buffer: Vec<u64>,
    offset: Option<usize>,
    restart: bool,
    done: bool,
}

pub(crate) fn list(dir: &Handle) -> Result<List<'_>, Code> {
    Ok(List {
        dir,
        buffer: vec![0; 64 * 1024 / size_of::<u64>()],
        offset: None,
        restart: true,
        done: false,
    })
}

impl List<'_> {
    fn fill(&mut self) -> Result<bool, Code> {
        let class = if self.restart {
            FileIdBothDirectoryRestartInfo
        } else {
            FileIdBothDirectoryInfo
        };
        self.restart = false;
        // SAFETY: the buffer is 8-byte aligned, writable, and its size is passed exactly.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                self.dir.handle.as_raw_handle(),
                class,
                self.buffer.as_mut_ptr().cast(),
                (self.buffer.len() * size_of::<u64>()) as u32,
            )
        };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            return if error == ERROR_NO_MORE_FILES {
                Ok(false)
            } else {
                Err(code(error))
            };
        }
        self.offset = Some(0);
        Ok(true)
    }
}

impl Iterator for List<'_> {
    type Item = Result<(OsString, Result<Meta, Code>), Code>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.done {
                return None;
            }
            let Some(offset) = self.offset else {
                match self.fill() {
                    Ok(true) => continue,
                    Ok(false) => {
                        self.done = true;
                        return None;
                    }
                    Err(code) => {
                        self.done = true;
                        return Some(Err(code));
                    }
                }
            };
            let base = self.buffer.as_ptr().cast::<u8>();
            let capacity = self.buffer.len() * size_of::<u64>();
            if offset + offset_of!(FILE_ID_BOTH_DIR_INFO, FileName) > capacity {
                self.done = true;
                return Some(Err("ioError"));
            }
            // SAFETY: the system wrote a chain of records into the buffer; `offset` is the
            // start of one, checked against the buffer size, and read unaligned.
            let record: FILE_ID_BOTH_DIR_INFO =
                unsafe { std::ptr::read_unaligned(base.add(offset).cast()) };
            let name_start = offset + offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            let name_len = record.FileNameLength as usize / 2;
            if name_start + name_len * 2 > capacity {
                self.done = true;
                return Some(Err("ioError"));
            }
            let units: Vec<u16> = (0..name_len)
                // SAFETY: bounds checked above; read unaligned because names follow 4-byte fields.
                .map(|i| unsafe {
                    std::ptr::read_unaligned(base.add(name_start + i * 2).cast::<u16>())
                })
                .collect();
            self.offset = match record.NextEntryOffset {
                0 => None,
                next => Some(offset + next as usize),
            };
            let name = OsString::from_wide(&units);
            if name == "." || name == ".." {
                continue;
            }
            let kind = kind(record.FileAttributes);
            let meta = Meta {
                kind,
                len: record.EndOfFile.max(0) as u64,
                mtime: Some(unix_seconds(record.LastWriteTime)),
                stamp: i128::from(record.LastWriteTime),
                // Enumeration does not report link counts; open_file checks them.
                links: None,
                id: (self.dir.volume, record.FileId as u64),
            };
            return Some(Ok((name, Ok(meta))));
        }
    }
}

/// Opens a regular, singly linked file for reading, but only if it is still the file that
/// `expected` describes.
pub(crate) fn open_file(parent: &Handle, name: &OsStr, expected: &Meta) -> Option<File> {
    let handle = nt_open(
        parent,
        name,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES,
        FILE_NON_DIRECTORY_FILE,
    )
    .ok()?;
    let actual = info(handle.as_raw_handle()).ok()?;
    (actual.kind == Kind::File && actual.id == expected.id && actual.links == Some(1))
        .then(|| File::from(handle))
}

pub(crate) fn file_meta(file: &File) -> Option<Meta> {
    info(file.as_raw_handle()).ok()
}

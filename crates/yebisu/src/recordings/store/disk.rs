//! The few things the store does to files, behind a trait so that tests can
//! end the process between any two of them and lose what was not synced.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// The end of a name that is not a file of ours yet.
const NEW: &str = "new";

pub(crate) trait Disk: Send + Sync {
    /// A new file with these bytes, readable by this app alone.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Returns once the file's bytes are on the disk itself.
    fn sync(&self, path: &Path) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Returns once the names in a folder are on the disk itself.
    fn sync_folder(&self, folder: &Path) -> io::Result<()>;
    fn create_folder(&self, folder: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    fn remove_folder(&self, folder: &Path) -> io::Result<()>;
    /// Bytes this app may still write.
    fn free(&self, folder: &Path) -> io::Result<u64>;
}

pub(crate) struct System;

impl Disk for System {
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)?.write_all(bytes)
    }

    fn sync(&self, path: &Path) -> io::Result<()> {
        File::open(path)?.sync_all()
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn sync_folder(&self, folder: &Path) -> io::Result<()> {
        File::open(folder)?.sync_all()
    }

    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        fs::remove_dir_all(folder)
    }

    fn free(&self, folder: &Path) -> io::Result<u64> {
        let of = rustix::fs::statvfs(folder)?;
        Ok(of.f_bavail.saturating_mul(of.f_frsize))
    }
}

/// Remembers that the disk had no room, for errors on their way up lose it.
pub(super) struct Watched {
    disk: Arc<dyn Disk>,
    full: AtomicBool,
}

impl Watched {
    pub(super) fn new(disk: Arc<dyn Disk>) -> Self {
        Self {
            disk,
            full: AtomicBool::new(false),
        }
    }

    pub(super) fn is_full(&self) -> bool {
        self.full.load(Ordering::Acquire)
    }

    /// The same, and forgets it.
    pub(super) fn take_full(&self) -> bool {
        self.full.swap(false, Ordering::AcqRel)
    }

    fn note(&self, result: io::Result<()>) -> io::Result<()> {
        if let Err(error) = &result
            && matches!(
                error.kind(),
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded
            )
        {
            self.full.store(true, Ordering::Release);
        }
        result
    }
}

impl Disk for Watched {
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.note(self.disk.write(path, bytes))
    }

    fn sync(&self, path: &Path) -> io::Result<()> {
        self.note(self.disk.sync(path))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.note(self.disk.rename(from, to))
    }

    fn sync_folder(&self, folder: &Path) -> io::Result<()> {
        self.note(self.disk.sync_folder(folder))
    }

    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        self.note(self.disk.create_folder(folder))
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.disk.remove_file(path)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        self.disk.remove_folder(folder)
    }

    fn free(&self, folder: &Path) -> io::Result<u64> {
        self.disk.free(folder)
    }
}

fn unfinished(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(NEW);
    path.with_file_name(name)
}

pub(crate) fn is_unfinished(path: &Path) -> bool {
    path.extension().is_some_and(|end| end == NEW)
}

/// Puts a whole file in place, in one step for whoever reads it. A crash of the
/// iPad may lose it.
pub(crate) fn place(disk: &dyn Disk, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = unfinished(path);
    write(disk, &new, bytes)?;
    disk.rename(&new, path)
}

/// What a full disk took of a file is of no use, and takes room.
fn write(disk: &dyn Disk, path: &Path, bytes: &[u8]) -> io::Result<()> {
    disk.write(path, bytes).inspect_err(|_| {
        let _ = disk.remove_file(path);
    })
}

/// Puts a whole file in place of another for good: after a crash it is the old
/// one until this returns, and then the new one.
pub(crate) fn replace(disk: &dyn Disk, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = unfinished(path);
    write(disk, &new, bytes)?;
    disk.sync(&new)?;
    disk.rename(&new, path)?;
    match path.parent() {
        Some(folder) => disk.sync_folder(folder),
        None => Ok(()),
    }
}

/// Removing what is not there is no error.
pub(crate) fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The names in a folder; none when it does not exist.
pub(crate) fn names(folder: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for entry in entries {
        found.extend(entry?.file_name().into_string().ok());
    }
    Ok(found)
}

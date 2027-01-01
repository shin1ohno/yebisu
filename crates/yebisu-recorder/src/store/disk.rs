//! Files that only their owner can read, and that are whole after a crash.

use crate::{Error, Result};
use rustix::process::geteuid;
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const FILE: u32 = 0o600;
const FOLDER: u32 = 0o700;
/// The ending of a file that is not whole yet. A crash can leave one; it means
/// nothing.
pub(crate) const NEW: &str = "new";

/// Comes before every change of a file or a folder. A test ends the program there,
/// as a kill does.
#[cfg(not(test))]
pub(crate) fn step() {}
#[cfg(test)]
pub(crate) use super::support::step;

/// The two calls by which bytes reach a disk, so that a test can refuse them.
pub trait Disk: Send + Sync {
    fn write(&self, mut file: &File, bytes: &[u8]) -> io::Result<()> {
        file.write_all(bytes)
    }

    fn sync(&self, file: &File) -> io::Result<()> {
        file.sync_data()
    }
}

/// The real one.
pub struct Plain;

impl Disk for Plain {}

/// Makes a folder for its owner alone, or checks that `path` is one. A link, or
/// a folder of somebody else, could lead the recordings anywhere.
pub(crate) fn own_folder(path: &Path) -> Result<()> {
    const WHAT: &str = "the recorder's folder";
    let made = DirBuilder::new().recursive(true).mode(FOLDER).create(path);
    let found = fs::symlink_metadata(path);
    // A link to a folder is no error for `create`, and a loose end is one.
    let found = match (made, found) {
        (_, Ok(found)) => found,
        (Err(error), _) | (_, Err(error)) => return Err(Error::io(WHAT)(error)),
    };
    if found.is_symlink() || !found.is_dir() {
        return Err(Error::refused(format!(
            "{} is not a plain folder; the recorder writes nowhere else than into its own",
            path.display()
        )));
    }
    if found.uid() != geteuid().as_raw() {
        return Err(Error::refused(format!(
            "{} belongs to another user",
            path.display()
        )));
    }
    if found.mode() & 0o777 != FOLDER {
        fs::set_permissions(path, fs::Permissions::from_mode(FOLDER)).map_err(Error::io(WHAT))?;
    }
    Ok(())
}

/// Gives `path` to its owner alone, if it is a plain file.
pub(crate) fn own_file(path: &Path) -> io::Result<()> {
    let found = fs::symlink_metadata(path)?;
    if found.is_file() && found.mode() & 0o777 != FILE {
        fs::set_permissions(path, fs::Permissions::from_mode(FILE))?;
    }
    Ok(())
}

/// Gives a folder and the files in it to their owner alone, as they were made. A
/// backup that was brought back can have changed that. The root lets nobody else
/// in, so what cannot be changed is not worth an error.
pub(crate) fn own_files(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        // Files that go in the meantime are fine too.
        let _ = own_file(&entry.path());
    }
    let mode = fs::Permissions::from_mode(FOLDER);
    if fs::symlink_metadata(folder)
        .is_ok_and(|found| found.is_dir() && found.mode() & 0o777 != FOLDER)
    {
        let _ = fs::set_permissions(folder, mode);
    }
}

pub(crate) fn new_folder(path: &Path) -> io::Result<()> {
    step();
    DirBuilder::new().mode(FOLDER).create(path)
}

/// Opens a file to append to, and makes it if it is missing.
pub(crate) fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .mode(FILE)
        .custom_flags(nofollow())
        .open(path)
}

/// An empty file to append to, in place of whatever had this name.
pub(crate) fn create(path: &Path) -> io::Result<File> {
    remove(path)?;
    step();
    OpenOptions::new()
        .create_new(true)
        .read(true)
        .append(true)
        .mode(FILE)
        .open(path)
}

fn nofollow() -> i32 {
    // The flag bits are the same type on every system the recorder runs on.
    rustix::fs::OFlags::NOFOLLOW.bits().cast_signed()
}

/// Puts `bytes` into `path` so that a reader, or a crash, finds either the old
/// file or the whole new one.
pub(crate) fn replace(disk: &dyn Disk, path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(disk, path, |put| put(bytes))
}

/// [`replace`] with what `write` puts, piece by piece.
pub(crate) fn replace_with<E: From<io::Error>>(
    disk: &dyn Disk,
    path: &Path,
    write: impl FnOnce(&mut dyn FnMut(&[u8]) -> io::Result<()>) -> Result<(), E>,
) -> Result<(), E> {
    let new = unfinished(path);
    let written = create(&new).map_err(E::from).and_then(|file| {
        write(&mut |bytes| disk.write(&file, bytes))?;
        disk.sync(&file)?;
        step();
        Ok(())
    });
    let named = || fs::rename(&new, path).and_then(|()| sync_folder_of(path));
    written
        .and_then(|()| named().map_err(E::from))
        .inspect_err(|_| {
            // What is left of it would only take room.
            let _ = fs::remove_file(&new);
        })
}

pub(crate) fn unfinished(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(NEW);
    name.into()
}

/// Makes a new or removed name last through a crash.
pub(crate) fn sync_folder_of(path: &Path) -> io::Result<()> {
    match path.parent() {
        // `sync_all` asks macOS for more than a folder can do.
        Some(folder) => Ok(rustix::fs::fsync(File::open(folder)?)?),
        None => Ok(()),
    }
}

/// Removes a file; one that is not there is as good as removed.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    step();
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Removes everything in a folder, and makes the folder if there is none.
pub(crate) fn empty_folder(folder: &Path) -> io::Result<()> {
    match new_folder(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    for entry in fs::read_dir(folder)? {
        remove(&entry?.path())?;
    }
    sync_folder_of(folder)
}

/// Removes a folder with everything in it. It loses its name first: one that is
/// half removed would look damaged, or as if its terminal had been forgotten.
pub(crate) fn remove_folder(folder: &Path) -> io::Result<()> {
    let going = unfinished(folder);
    let gone = |path: &Path| {
        step();
        match fs::remove_dir_all(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    };
    if !folder.exists() {
        return gone(&going);
    }
    gone(&going)?;
    step();
    fs::rename(folder, &going)?;
    sync_folder_of(folder)?;
    gone(&going)
}

/// A file of at most `limit` bytes; `None` when there is none.
pub(crate) fn read(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let len = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(usize::try_from(len.min(limit)).unwrap_or(0));
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            ErrorKind::FileTooLarge,
            "larger than any we write",
        ));
    }
    Ok(Some(bytes))
}

#[cfg(test)]
#[path = "disk_tests.rs"]
mod tests;

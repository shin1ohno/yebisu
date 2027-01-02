//! Replacing one of the app's small state files whole.
//!
//! A crash, a kill or a power loss leaves the old file or the new one: the
//! new bytes go to a pending file beside it, reach the disk before the
//! rename, and the rename reaches it before the save counts as done
//! (herdr-app #2135: without the first sync a file came back full of zeros).
//! Blocking file I/O: never on the UI thread.
use std::{
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
};

/// The steps on the disk, so a test can watch their order and fail one.
trait Files {
    type File;
    fn create(&mut self, path: &Path) -> io::Result<Self::File>;
    fn write(&mut self, file: &mut Self::File, bytes: &[u8]) -> io::Result<()>;
    fn sync(&mut self, file: &Self::File) -> io::Result<()>;
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()>;
    fn sync_directory(&mut self, directory: &Path) -> io::Result<()>;
    fn remove(&mut self, path: &Path) -> io::Result<()>;
}

struct Disk;

impl Files for Disk {
    type File = fs::File;
    fn create(&mut self, path: &Path) -> io::Result<fs::File> {
        fs::File::create(path)
    }
    fn write(&mut self, file: &mut fs::File, bytes: &[u8]) -> io::Result<()> {
        file.write_all(bytes)
    }
    fn sync(&mut self, file: &fs::File) -> io::Result<()> {
        file.sync_all()
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
    fn sync_directory(&mut self, directory: &Path) -> io::Result<()> {
        fs::File::open(directory)?.sync_all()
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
}

/// Makes `root` if needed and replaces its file `name` with `bytes` through
/// `pending`, a name no other store uses. After an error the old file is as
/// it was, unless only the last step failed (the rename may then be lost
/// with the power, never the file).
pub(crate) fn write_atomic(root: &Path, name: &str, pending: &str, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(root)?;
    replace(&mut Disk, root, (name, pending), bytes)
}

fn replace<F: Files>(
    files: &mut F,
    root: &Path,
    (name, pending): (&str, &str),
    bytes: &[u8],
) -> io::Result<()> {
    let pending = root.join(pending);
    let result = (|| {
        let mut file = files.create(&pending)?;
        files.write(&mut file, bytes)?;
        files.sync(&file)?;
        files.rename(&pending, &root.join(name))?;
        files.sync_directory(root)
    })();
    if result.is_err() {
        // Gone already when only the directory's sync failed.
        let _ = files.remove(&pending);
    }
    result
}

/// Moves a file that holds nothing readable out of the way, to the same name
/// with the extension `damaged`, so that it can still be looked at.
pub(crate) fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let aside = path.with_extension("damaged");
    set_aside_as(path, &aside)?;
    Ok(aside)
}

/// The same under the name `aside`, for a store that keeps more than one.
pub(crate) fn set_aside_as(path: &Path, aside: &Path) -> io::Result<()> {
    Disk.rename(path, aside)?;
    match path.parent() {
        Some(directory) => Disk.sync_directory(directory),
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "persist_tests.rs"]
mod tests;

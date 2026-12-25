//! The state directory (docs/bell.md, "Operating it"): only its owner may enter
//! it, files are replaced whole, and what is read back has a size limit.
//!
//! Everything here blocks on the disk. Async tasks call it from
//! `spawn_blocking`.

use crate::{Error, Result, random};
use rustix::{fs::OFlags, process::geteuid};
use std::{
    ffi::OsString,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Read as _, Write as _},
    os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
};

const FOLDER: &str = "yebisu-bell";

/// Turns an IO error into one that names the action and the file.
pub(crate) fn failed(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::File {
        action,
        path,
        source,
    }
}

pub(crate) fn refused(action: &'static str, path: &Path, why: &'static str) -> Error {
    failed(action, path)(io::Error::new(ErrorKind::PermissionDenied, why))
}

/// Never follows a link, and never waits for the other end of a pipe that was
/// put in a file's place.
pub(crate) fn no_links(options: &mut OpenOptions) -> &mut OpenOptions {
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
    options.custom_flags(i32::try_from(flags.bits()).unwrap_or(0))
}

/// Where the state directory is, by the environment that `variable` reads:
/// `YEBISU_BELL_STATE`, else `XDG_STATE_HOME`, else the home directory.
pub fn locate_with(variable: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
    let set = |name: &str| {
        variable(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(path) = set("YEBISU_BELL_STATE") {
        return if path.is_absolute() {
            Ok(path)
        } else {
            Err(Error::Unsupported(
                "YEBISU_BELL_STATE must be an absolute path",
            ))
        };
    }
    // The XDG specification says to ignore a relative path.
    if let Some(path) = set("XDG_STATE_HOME").filter(|path| path.is_absolute()) {
        return Ok(path.join(FOLDER));
    }
    set("HOME")
        .filter(|path| path.is_absolute())
        .map(|home| home.join(".local/state").join(FOLDER))
        .ok_or(Error::NotFound("home directory"))
}

/// [`locate_with`] for the environment of this process.
pub fn locate() -> Result<PathBuf> {
    locate_with(|name| std::env::var_os(name))
}

/// A directory that belongs to this user alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateDir(PathBuf);

impl StateDir {
    /// Creates the directory if it is missing. Refuses one that another user
    /// owns or may enter, because keys and questions' identifiers are in it.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)
            .map_err(failed("create", &path))?;
        let found = fs::symlink_metadata(&path).map_err(failed("read", &path))?;
        if !found.is_dir() {
            return Err(refused("use", &path, "it is not a directory itself"));
        }
        if found.uid() != geteuid().as_raw() {
            return Err(refused("use", &path, "it belongs to another user"));
        }
        if found.mode() & 0o077 != 0 {
            return Err(refused(
                "use",
                &path,
                "other users may enter it; make it private with chmod 700",
            ));
        }
        Ok(Self(path))
    }

    /// The state directory of this user.
    pub fn of_this_user() -> Result<Self> {
        Self::open(locate()?)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// A directory inside this one, under the same rules.
    pub fn directory(&self, name: &str) -> Result<Self> {
        Self::open(self.child(name)?)
    }

    /// Joins one plain file name, so no name can lead out of the directory.
    fn child(&self, name: &str) -> Result<PathBuf> {
        let plain = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0']);
        plain
            .then(|| self.0.join(name))
            .ok_or(Error::NotFound("file of that name"))
    }

    /// Reads a file of at most `limit` bytes; `None` when there is none.
    pub fn read(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>> {
        let path = self.child(name)?;
        let file = match no_links(OpenOptions::new().read(true)).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed("open", &path)(error)),
        };
        let found = file.metadata().map_err(failed("read", &path))?;
        if !found.is_file() {
            return Err(refused("read", &path, "it is not a regular file"));
        }
        let mut bytes = Vec::new();
        // One byte more than allowed tells a full file from a too long one.
        let most = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
        file.take(most)
            .read_to_end(&mut bytes)
            .map_err(failed("read", &path))?;
        if bytes.len() > limit {
            let source = io::Error::new(ErrorKind::InvalidData, "it is larger than allowed");
            return Err(failed("read", &path)(source));
        }
        Ok(Some(bytes))
    }

    /// Replaces a file as a whole: after a crash it has the old or the new
    /// content, never a mixture.
    pub fn write_private(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.child(name)?;
        let draft = self.draft(name, bytes)?;
        fs::rename(&draft, &path).map_err(|error| {
            // The next write uses another name; a leftover draft is only litter.
            let _ = fs::remove_file(&draft);
            failed("replace", &path)(error)
        })?;
        self.sync()
    }

    /// Removes a file; one that is not there is fine.
    pub(crate) fn remove(&self, name: &str) -> Result<()> {
        let path = self.child(name)?;
        match fs::remove_file(&path) {
            Ok(()) => self.sync(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(failed("remove", &path)(error)),
        }
    }

    /// Writes a file that must not exist yet. Returns `false`, and changes
    /// nothing, when another process was first.
    pub fn create_private(&self, name: &str, bytes: &[u8]) -> Result<bool> {
        let path = self.child(name)?;
        let draft = self.draft(name, bytes)?;
        // Linking fails when the name is taken, where a rename would replace it.
        let linked = fs::hard_link(&draft, &path);
        let _ = fs::remove_file(&draft);
        match linked {
            Ok(()) => self.sync().map(|()| true),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(failed("create", &path)(error)),
        }
    }

    /// The content under a temporary name, synced.
    fn draft(&self, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        let mark = u64::from_be_bytes(random::bytes()?);
        let draft = self.child(&format!(".{name}.{mark:016x}.tmp"))?;
        let write = || {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&draft)?;
            file.write_all(bytes)?;
            file.sync_all()
        };
        write().map_err(|error| {
            let _ = fs::remove_file(&draft);
            failed("write", &draft)(error)
        })?;
        Ok(draft)
    }

    /// Makes names durable: a rename is only safe once its directory is synced.
    pub(crate) fn sync(&self) -> Result<()> {
        File::open(&self.0)
            .and_then(|directory| directory.sync_all())
            .map_err(failed("sync", &self.0))
    }
}

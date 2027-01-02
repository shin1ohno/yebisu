//! The settings file itself: read with a limit, backed up once, replaced as a
//! whole.

use crate::{Error, Result};
use std::{
    fs::{self, OpenOptions, Permissions},
    io::{self, ErrorKind, Read as _, Write as _},
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
};

const MAX_SETTINGS: u64 = 4 * 1024 * 1024;
const NAME: &str = "settings.json";
const BACKUP: &str = "settings.json.before-yebisu-bell";

#[derive(Clone, Debug)]
pub(super) struct SettingsFile {
    directory: PathBuf,
}

fn failed(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::File {
        action,
        path,
        source,
    }
}

impl SettingsFile {
    pub(super) fn new(directory: &Path) -> Self {
        Self {
            directory: directory.to_owned(),
        }
    }

    pub(super) fn path(&self) -> PathBuf {
        self.directory.join(NAME)
    }

    pub(super) fn wrong(&self, reason: &'static str) -> Error {
        Error::Settings {
            path: self.path(),
            reason,
        }
    }

    pub(super) fn read(&self) -> Result<Option<String>> {
        let path = self.path();
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed("cannot read", &path)(error)),
        };
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS + 1)
            .read_to_end(&mut bytes)
            .map_err(failed("cannot read", &path))?;
        if bytes.len() as u64 > MAX_SETTINGS {
            return Err(self.wrong("it is too large"));
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| self.wrong("it is not UTF-8"))
    }

    /// Keeps the first version ever seen; later ones already have our entries.
    pub(super) fn back_up(&self, old: &str) -> Result<Option<PathBuf>> {
        let path = self.directory.join(BACKUP);
        let mut options = OpenOptions::new();
        match options.write(true).create_new(true).mode(0o600).open(&path) {
            Ok(mut file) => {
                file.write_all(old.as_bytes())
                    .and_then(|()| file.sync_all())
                    .map_err(failed("cannot write", &path))?;
                Ok(Some(path))
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(Some(path)),
            Err(error) => Err(failed("cannot write", &path)(error)),
        }
    }

    /// Replaces the file as a whole. `false`: somebody else changed it since
    /// it was read.
    pub(super) fn replace(&self, old: Option<&str>, new: &str) -> Result<bool> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.directory)
            .map_err(failed("cannot create", &self.directory))?;
        let settings = self.path();
        // Dotfile managers link this file; the link itself must stay.
        let target = match fs::canonicalize(&settings) {
            Ok(target) => target,
            Err(error) if error.kind() == ErrorKind::NotFound => settings,
            Err(error) => return Err(failed("cannot find", &settings)(error)),
        };
        let mode = fs::metadata(&target).map_or(0o600, |file| file.permissions().mode() & 0o777);
        let draft =
            target.with_file_name(format!(".settings.json.yebisu-bell-{}", std::process::id()));
        // Left by an earlier process of the same number.
        let _ = fs::remove_file(&draft);
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&draft)
            .and_then(|mut file| {
                file.write_all(new.as_bytes())?;
                file.set_permissions(Permissions::from_mode(mode))?;
                file.sync_all()
            });
        let replaced = written
            .map_err(failed("cannot write", &draft))
            .and_then(|()| {
                if self.read()?.as_deref() != old {
                    return Ok(false);
                }
                fs::rename(&draft, &target).map_err(failed("cannot replace", &target))?;
                Ok(true)
            });
        if !matches!(replaced, Ok(true)) {
            let _ = fs::remove_file(&draft);
        }
        replaced
    }
}

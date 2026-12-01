//! The settings file path the owner entered for a saved host, and the owner's
//! approval of the reader profile for that host (security-plan-2 sections 2
//! and 3: the path is independently known FILE data; nothing is discovered).
//! One small file beside `yebisu-hosts.json`, so the saved-hosts record and
//! its other writers are untouched.
#[cfg(any(target_os = "ios", test))]
use super::settings_file_guard::{self, Token};
use super::{Store, settings_file_guard::Guard};
use crate::{Error, Result};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read as _, Write as _},
};

const FILE: &str = "yebisu-host-settings-files.json";
/// The one reader profile an owner can approve.
pub(crate) const READER_PYTHON3_ISOLATED: &str = "python3-isolated-1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettingsFile {
    pub(crate) path: String,
    /// The owner approved the reader profile for this host.
    pub(crate) reader_approved: bool,
}

fn invalid(message: &str) -> Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message).into()
}

impl Store {
    fn settings_files(&self) -> Result<BTreeMap<String, SettingsFile>> {
        let mut bytes = Vec::new();
        match fs::File::open(self.root.join(FILE)) {
            Ok(file) => {
                file.take(65537).read_to_end(&mut bytes)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(BTreeMap::new());
            }
            Err(error) => return Err(error.into()),
        }
        if bytes.len() > 65536 {
            return Err(invalid("settings files too large"));
        }
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| invalid(&error.to_string()))?;
        if value["version"] != 1 {
            return Err(invalid("unsupported settings files version"));
        }
        let mut files = BTreeMap::new();
        let entries = value["files"]
            .as_object()
            .ok_or_else(|| invalid("missing files"))?;
        for (target, entry) in entries {
            let path = entry["path"]
                .as_str()
                .ok_or_else(|| invalid("missing path"))?;
            #[cfg(any(target_os = "ios", test))]
            crate::host_settings::ConfigPath::new(path).map_err(|_| Error::SettingsFilePath)?;
            files.insert(
                target.clone(),
                SettingsFile {
                    path: path.to_owned(),
                    reader_approved: entry["reader"] == READER_PYTHON3_ISOLATED,
                },
            );
        }
        Ok(files)
    }

    /// The owner's entry for `target`, if any. Reads one small file.
    pub(crate) fn settings_file(&self, target: &str) -> Result<Option<SettingsFile>> {
        Ok(self.settings_files()?.remove(target))
    }

    /// Loads the saved entry and its current host-incarnation token under one guard.
    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn load_settings_file(&self, target: &str) -> Result<(Token, Option<SettingsFile>)> {
        let guard = settings_file_guard::lock()?;
        if !self.load_hosts()?.targets.iter().any(|host| host == target) {
            return Err(Error::SettingsFileStale);
        }
        let token = Token {
            root: self.root.clone(),
            target: target.to_owned(),
            epoch: guard.epoch()?,
        };
        Ok((token, self.settings_file(target)?))
    }

    /// Writes only while the token still identifies a saved host incarnation.
    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn set_settings_file(&self, token: &Token, file: &SettingsFile) -> Result<()> {
        crate::host_settings::ConfigPath::new(&file.path).map_err(|_| Error::SettingsFilePath)?;
        let guard = settings_file_guard::lock()?;
        if token.root != self.root
            || token.epoch != guard.epoch()?
            || !self
                .load_hosts()?
                .targets
                .iter()
                .any(|host| host == &token.target)
        {
            return Err(Error::SettingsFileStale);
        }
        let mut files = self.settings_files()?;
        files.insert(token.target.clone(), file.clone());
        self.write_settings_files(&files)
    }

    pub(super) fn forget_settings_file_locked(&self, target: &str, _guard: &Guard) -> Result<()> {
        let mut files = self.settings_files()?;
        if files.remove(target).is_none() {
            return Ok(());
        }
        self.write_settings_files(&files)
    }

    fn write_settings_files(&self, files: &BTreeMap<String, SettingsFile>) -> Result<()> {
        fs::create_dir_all(&self.root)?;
        let pending = self.root.join("yebisu-host-settings-files.pending");
        let entries: serde_json::Map<String, serde_json::Value> = files
            .iter()
            .map(|(target, file)| {
                (
                    target.clone(),
                    serde_json::json!({
                        "path": file.path,
                        "reader": file.reader_approved.then_some(READER_PYTHON3_ISOLATED),
                    }),
                )
            })
            .collect();
        let bytes = serde_json::json!({"version": 1, "files": entries}).to_string();
        if bytes.len() > 65536 {
            return Err(invalid("settings files too large"));
        }
        let result = (|| -> Result<()> {
            let mut out = fs::File::create(&pending)?;
            out.write_all(bytes.as_bytes())?;
            out.sync_all()?;
            fs::rename(&pending, self.root.join(FILE))?;
            fs::File::open(&self.root)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&pending);
        }
        result
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "settings_file_tests.rs"]
mod tests;

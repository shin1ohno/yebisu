//! The settings file path the owner entered for a saved host, and the owner's
//! approval of the reader profile for that host (security-plan-2 sections 2
//! and 3: the path is independently known FILE data; nothing is discovered).
//! One small file beside `yebisu-hosts.json`, so the saved-hosts record and
//! its other writers are untouched.
use super::Store;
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
        for (target, entry) in value["files"].as_object().into_iter().flatten() {
            let path = entry["path"]
                .as_str()
                .ok_or_else(|| invalid("missing path"))?;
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

    /// Records `file` for `target`: written to a pending file, flushed and
    /// renamed over the old one, as `yebisu-hosts.json` is. A path the reader
    /// would refuse is refused here, so a saved entry is always readable data.
    /// No screen calls this yet (docs/p15-readonly-model/TODO.md): tests and the
    /// owner's seeding are its only callers.
    #[cfg(test)]
    pub(crate) fn set_settings_file(&self, target: &str, file: &SettingsFile) -> Result<()> {
        crate::host_settings::ConfigPath::new(&file.path)
            .map_err(|_| invalid("not an absolute plain file path"))?;
        let mut files = self.settings_files()?;
        files.insert(target.to_owned(), file.clone());
        self.write_settings_files(&files)
    }

    /// Forgets the entry of a deleted host.
    pub(crate) fn forget_settings_file(&self, target: &str) -> Result<()> {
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
        let result = (|| -> Result<()> {
            let mut out = fs::File::create(&pending)?;
            out.write_all(
                serde_json::json!({"version": 1, "files": entries})
                    .to_string()
                    .as_bytes(),
            )?;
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

#[cfg(test)]
#[path = "settings_file_tests.rs"]
mod tests;

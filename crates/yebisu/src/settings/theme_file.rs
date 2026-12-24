//! The imported theme's own file, beside the settings file: 256 colours do not
//! fit in that one's 4,096 bytes. The settings worker reads and writes both.
//!
//! A file that cannot be read never fails the settings, and nothing deletes or
//! replaces it until another theme is imported.
use crate::{
    Error, Result,
    theme_picker::custom::{CustomTheme, LIMIT},
};
use std::{
    fs,
    io::{Read as _, Write as _},
    path::Path,
    sync::Arc,
};

const FILE: &str = "yebisu-theme.json";
const PENDING: &str = "yebisu-theme.pending";

fn read(root: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(root.join(FILE))?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn load(root: &Path) -> Option<Arc<CustomTheme>> {
    let bytes = match read(root) {
        Ok(bytes) => bytes,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(%error, "imported theme not read");
            }
            return None;
        }
    };
    match CustomTheme::parse(&bytes) {
        Ok(theme) => Some(Arc::new(theme)),
        Err(error) => {
            tracing::warn!(%error, "imported theme refused");
            None
        }
    }
}

/// Writes `theme` when the file holds something else.
pub(super) fn save(root: &Path, theme: Option<&CustomTheme>) -> Result<()> {
    let Some(theme) = theme else {
        return Ok(());
    };
    let bytes = serde_json::to_vec(&theme.to_json())
        .map_err(|_| Error::Settings("invalid imported theme".into()))?;
    if read(root).is_ok_and(|stored| stored == bytes) {
        return Ok(());
    }
    let pending = root.join(PENDING);
    let result = (|| -> Result<()> {
        let mut file = fs::File::create(&pending)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&pending, root.join(FILE))?;
        fs::File::open(root)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

#[cfg(test)]
#[path = "theme_file_tests.rs"]
mod tests;

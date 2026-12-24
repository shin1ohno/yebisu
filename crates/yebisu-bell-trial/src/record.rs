//! Reads the program's host record from its files.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::evidence::Line;
use crate::{Error, Result};

const LONGEST_FILE: u64 = 64 * 1024 * 1024;

/// All lines in file order, and the raw text of each line that is not a JSON
/// object. A last line without its line feed is still being written and counts
/// as neither.
pub fn read(state: &Path) -> Result<(Vec<Line>, Vec<String>)> {
    let directory = state.join("record");
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(&directory) {
        Ok(entries) => entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|end| end == "jsonl"))
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(source) => {
            return Err(Error::File {
                action: "list",
                path: directory,
                source,
            });
        }
    };
    paths.sort();
    let (mut lines, mut broken) = (Vec::new(), Vec::new());
    for path in paths {
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = read_text(&path)?;
        let complete = text.rfind('\n').map_or("", |end| &text[..end]);
        for (index, line) in complete.lines().enumerate() {
            match serde_json::from_str::<Value>(line) {
                Ok(fields) if fields.is_object() => lines.push(Line {
                    file: file.clone(),
                    number: index + 1,
                    fields,
                }),
                _ => broken.push(line.to_owned()),
            }
        }
    }
    Ok((lines, broken))
}

/// Files and sockets below `directory` that somebody else on the host could
/// open. The contract wants 0700 for the directory and 0600 for every file.
pub fn readable_by_others(directory: &Path) -> Result<Vec<String>> {
    use std::os::unix::fs::PermissionsExt as _;
    let error = |source| Error::File {
        action: "list",
        path: directory.to_owned(),
        source,
    };
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).map_err(error)? {
        let entry = entry.map_err(error)?;
        let Ok(metadata) = entry.metadata() else {
            // Removed at this moment, as a socket at the end of the program.
            continue;
        };
        if metadata.is_dir() {
            found.extend(readable_by_others(&entry.path())?);
        } else if metadata.permissions().mode() & 0o077 != 0 {
            found.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    found.sort();
    Ok(found)
}

/// A file as text, cut at a size no test run reaches.
pub fn read_text(path: &Path) -> Result<String> {
    use std::io::Read as _;
    let io = |source| Error::File {
        action: "read",
        path: path.to_owned(),
        source,
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(io)?
        .take(LONGEST_FILE)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

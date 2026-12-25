//! Reads the record back. A damaged line is reported and skipped: one bad line
//! must not hide the lines after it.

use super::FOLDER;
use crate::{Result, paths, paths::StateDir};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, BufRead as _, BufReader, Read as _},
    path::PathBuf,
};
use yebisu_bell_core::record::Line;

pub(super) const EXTENSION: &str = ".jsonl";
/// The longest line in bytes. The writer never writes a longer one.
pub(super) const MAX_LINE: usize = 16 * 1024;

/// One line, or what is wrong at this place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Line(Line),
    Damaged(Damage),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    /// The file's name inside the record's directory.
    pub file: String,
    /// The line in that file, from 1.
    pub line: u64,
    pub fault: Fault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Not a line of a record, or longer than any line is.
    Unreadable,
    /// The file ends inside a line: a crash, or a line that is being written now.
    Torn,
    /// So many lines are missing before the next one.
    Missing(u64),
    /// The next line's number was used before.
    Repeated,
}

/// The whole record of `state`, oldest line first. Blocks on the disk.
pub fn read(state: &StateDir) -> Result<Reader> {
    let folder = state.directory(FOLDER)?;
    let names = names(&folder)?;
    let mut reader = Reader::over(&folder, names);
    reader.last = Some(0);
    Ok(reader)
}

/// The files of the record as they are on disk, oldest first, for a report that
/// judges their damage itself. Blocks on the disk.
pub fn contents(state: &StateDir) -> Result<impl Iterator<Item = Result<Vec<u8>>>> {
    let folder = state.directory(FOLDER)?;
    let names = names(&folder)?;
    Ok(names.into_iter().map(move |name| {
        let path = folder.path().join(name);
        let mut bytes = Vec::new();
        paths::no_links(OpenOptions::new().read(true))
            .open(&path)
            .and_then(|mut file| file.read_to_end(&mut bytes))
            .map_err(paths::failed("read", &path))?;
        Ok(bytes)
    }))
}

/// The names of the record's files in the order of their lines.
pub(super) fn names(folder: &StateDir) -> Result<Vec<String>> {
    let failed = || paths::failed("list", folder.path());
    let mut names = Vec::new();
    for entry in fs::read_dir(folder.path()).map_err(failed())? {
        let name = entry.map_err(failed())?.file_name();
        if let Some(name) = name.to_str().filter(|name| is_ours(name)) {
            names.push(name.to_owned());
        }
    }
    names.sort_unstable();
    Ok(names)
}

/// `2026-12.jsonl`
fn is_ours(name: &str) -> bool {
    let Some(month) = name.strip_suffix(EXTENSION) else {
        return false;
    };
    month.len() == 7
        && month.bytes().enumerate().all(|(index, byte)| {
            if index == 4 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

struct Open {
    name: String,
    path: PathBuf,
    file: BufReader<File>,
    line: u64,
}

/// Every line of some files. After an error of the disk it ends.
pub struct Reader {
    folder: PathBuf,
    names: VecDeque<String>,
    open: Option<Open>,
    /// A line whose number showed damage before it; it follows the report.
    held: Option<Line>,
    /// The number of the last line; `None` when the start is not in these files.
    last: Option<u64>,
    /// The file read last does not end with a line feed.
    unended: bool,
}

impl Reader {
    pub(super) fn over(folder: &StateDir, names: Vec<String>) -> Self {
        Self {
            folder: folder.path().to_owned(),
            names: names.into(),
            open: None,
            held: None,
            last: None,
            unended: false,
        }
    }

    /// Whether the next line written to the newest file would continue an older
    /// one. Known once everything is read.
    pub(super) fn is_unended(&self) -> bool {
        self.unended
    }

    fn next_item(&mut self) -> Result<Option<Item>> {
        if let Some(line) = self.held.take() {
            return Ok(Some(Item::Line(line)));
        }
        loop {
            let Some(open) = &mut self.open else {
                let Some(name) = self.names.pop_front() else {
                    return Ok(None);
                };
                let path = self.folder.join(&name);
                let file = paths::no_links(OpenOptions::new().read(true))
                    .open(&path)
                    .map_err(paths::failed("open", &path))?;
                self.unended = false;
                self.open = Some(Open {
                    name,
                    path,
                    file: BufReader::new(file),
                    line: 0,
                });
                continue;
            };
            let found = next_line(&mut open.file).map_err(paths::failed("read", &open.path))?;
            let Some(found) = found else {
                self.open = None;
                continue;
            };
            open.line += 1;
            self.unended = matches!(found, Found::Unended(_));
            let damaged = |fault| {
                Item::Damaged(Damage {
                    file: open.name.clone(),
                    line: open.line,
                    fault,
                })
            };
            let (bytes, fault) = match found {
                Found::Whole(bytes) => (bytes, Fault::Unreadable),
                // A write can also be cut right before its line feed. Then the
                // line is there, and its number is used.
                Found::Unended(bytes) => (bytes, Fault::Torn),
                Found::TooLong => return Ok(Some(damaged(Fault::Unreadable))),
            };
            let Ok(line) = serde_json::from_slice::<Line>(&bytes) else {
                return Ok(Some(damaged(fault)));
            };
            let expected = self.last.map(|last| last.saturating_add(1));
            self.last = Some(self.last.unwrap_or(0).max(line.seq));
            let fault = match expected {
                Some(expected) if line.seq > expected => Fault::Missing(line.seq - expected),
                Some(expected) if line.seq < expected => Fault::Repeated,
                _ => return Ok(Some(Item::Line(line))),
            };
            let report = damaged(fault);
            self.held = Some(line);
            return Ok(Some(report));
        }
    }
}

impl Iterator for Reader {
    type Item = Result<Item>;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.next_item();
        if item.is_err() {
            self.names.clear();
            self.open = None;
        }
        item.transpose()
    }
}

enum Found {
    Whole(Vec<u8>),
    /// The file ends here without a line feed.
    Unended(Vec<u8>),
    TooLong,
}

/// Reads up to the next line feed, but never keeps more than one line's worth.
fn next_line(file: &mut BufReader<File>) -> io::Result<Option<Found>> {
    let most = u64::try_from(MAX_LINE).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    if file.by_ref().take(most).read_until(b'\n', &mut bytes)? == 0 {
        return Ok(None);
    }
    if bytes.last() == Some(&b'\n') {
        return Ok(Some(Found::Whole(bytes)));
    }
    let mut skipped = Vec::new();
    loop {
        skipped.clear();
        if file.by_ref().take(most).read_until(b'\n', &mut skipped)? == 0 {
            return Ok(Some(Found::Unended(bytes)));
        }
        if skipped.last() == Some(&b'\n') {
            return Ok(Some(Found::TooLong));
        }
    }
}

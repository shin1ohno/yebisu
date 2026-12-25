//! The only writer of the record: one thread, one open file.

use super::{
    Append, Copies, Room,
    reader::{self, Item},
    recover::{Recovered, Recovery},
    reserve::{Reserve, is_full},
};
use crate::{
    Error, Result,
    clock::SharedClock,
    paths::{self, StateDir},
};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, ErrorKind, Write as _},
    os::unix::fs::OpenOptionsExt as _,
    path::PathBuf,
};
use tokio::sync::mpsc;
use yebisu_bell_core::{
    id::Epoch,
    record::{Event, Line},
    report::RECORD_GAP,
};

const LOCK: &str = "lock";
/// Appends that share one sync. Callers wait for the disk, not for each other.
const TOGETHER: usize = 64;

pub(super) struct Writer {
    files: Files,
    clock: SharedClock,
    epoch: Epoch,
    /// The number of the last line on disk.
    last: u64,
    reserve: Reserve,
    room: Room,
    /// Held while this process writes; the system releases it at the end.
    _lock: File,
}

impl Writer {
    pub(super) fn open(
        folder: StateDir,
        clock: SharedClock,
        epoch: Epoch,
        room: Room,
    ) -> Result<(Self, Recovered)> {
        let lock = lock(&folder)?;
        let names = reader::names(&folder)?;
        // A file holds a month, so the two newest cover weeks of earlier runs
        // at any time, and starting does not get slower over the years.
        let newest = names.len().saturating_sub(2);
        let mut recovery = Recovery::default();
        let mut last = 0;
        let mut damaged_end = false;
        let mut lines = reader::Reader::over(&folder, names[newest..].to_vec());
        for item in &mut lines {
            match item? {
                Item::Line(line) => {
                    last = last.max(line.seq);
                    damaged_end = false;
                    recovery.take(&line);
                }
                Item::Damaged(_) => damaged_end = true,
            }
        }
        let unended = lines.is_unended();
        // A run that lasts for months began in an older file.
        for name in names[..newest].iter().rev() {
            if recovery.knows_home() {
                break;
            }
            for item in reader::Reader::over(&folder, vec![name.clone()]) {
                if let Item::Line(line) = item?
                    && let Event::Start { host, .. } = line.event
                {
                    recovery.home(host);
                }
            }
        }
        let mut reserve = Reserve::new(folder.clone());
        reserve.keep(clock.mono_ms());
        room.is_low(!reserve.is_there());
        let mut files = Files {
            folder,
            current: None,
        };
        if let Some(name) = names.last() {
            files.current = Some(files.open(name.clone())?);
        }
        let mut writer = Self {
            files,
            clock,
            epoch,
            last,
            reserve,
            room,
            _lock: lock,
        };
        // A torn line stays as it is, because this record only grows. The next
        // line must not continue it.
        if unended {
            writer.files.append(b"\n", String::new())?;
        }
        if damaged_end {
            writer.append(&[Event::Gap {
                source: RECORD_GAP.to_owned(),
            }])?;
        }
        Ok((writer, recovery.finish()))
    }

    pub(super) fn run(mut self, mut appends: mpsc::Receiver<Append>, copies: &Copies) {
        while let Some(first) = appends.blocking_recv() {
            let mut last = first.last;
            let mut together = vec![first];
            while !last
                && together.len() < TOGETHER
                && let Ok(next) = appends.try_recv()
            {
                last = next.last;
                together.push(next);
            }
            self.write(together, copies);
            if last {
                return;
            }
        }
    }

    /// Writes what waits with one sync, and tells every caller the result.
    fn write(&mut self, together: Vec<Append>, copies: &Copies) {
        let mut bytes = Vec::new();
        let mut last = self.last;
        let mut waiting = Vec::with_capacity(together.len());
        let mut written = Vec::new();
        let (at_ms, mono_ms) = (self.clock.wall_ms(), self.clock.mono_ms());
        // Asked once for all: a full disk does not empty itself in between.
        let others = together.iter().any(|append| append.can_wait);
        let others = others && self.reserve.has_room_for_others();
        for append in together {
            if append.can_wait && !others {
                let error = Error::Refused("the room that is left is for this host's own lines");
                let _ = append.done.send(Err(error));
                continue;
            }
            match self.encode(&append.events, last, at_ms, mono_ms) {
                Ok(lines) => {
                    bytes.extend_from_slice(&lines);
                    let numbers = last.saturating_add(1)..;
                    last = last.saturating_add(count(&append.events));
                    let line = |(seq, event)| self.line(seq, event, at_ms, mono_ms);
                    written.extend(numbers.zip(append.events).map(line));
                    waiting.push(append.done);
                }
                Err(error) => {
                    let _ = append.done.send(Err(error));
                }
            }
        }
        let result = self.save(&bytes, at_ms);
        self.reserve.keep(mono_ms);
        self.room.is_low(!self.reserve.is_there());
        if result.is_ok() {
            self.last = last;
            // Before anybody goes on, so a hub hears of a question's line first
            // and only then of the question.
            copies.written(written);
        }
        for done in waiting {
            let _ = done.send(match &result {
                Ok(()) => Ok(()),
                Err(error) => Err(copy(error)),
            });
        }
    }

    /// Appends, with the help of the reserve when the disk is full.
    fn save(&mut self, bytes: &[u8], at_ms: u64) -> Result<()> {
        let result = self.files.append(bytes, month(at_ms));
        match result {
            Err(error) if is_full(&error) && self.reserve.release() => {
                self.files.append(bytes, month(at_ms))
            }
            result => result,
        }
    }

    fn append(&mut self, events: &[Event]) -> Result<()> {
        let at_ms = self.clock.wall_ms();
        let bytes = self.encode(events, self.last, at_ms, self.clock.mono_ms())?;
        self.save(&bytes, at_ms)?;
        self.last = self.last.saturating_add(count(events));
        Ok(())
    }

    fn line(&self, seq: u64, event: Event, at_ms: u64, mono_ms: u64) -> Line {
        Line {
            seq,
            at_ms,
            mono_ms,
            epoch: self.epoch,
            event,
        }
    }

    fn encode(&self, events: &[Event], last: u64, at_ms: u64, mono_ms: u64) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(events.len() * 256);
        for (seq, event) in (last.saturating_add(1)..).zip(events) {
            let start = bytes.len();
            let line = self.line(seq, event.clone(), at_ms, mono_ms);
            serde_json::to_writer(&mut bytes, &line).map_err(|_| yebisu_bell_core::Error::Json)?;
            bytes.push(b'\n');
            // The reader refuses longer lines, so writing one would lose it.
            if bytes.len() - start > reader::MAX_LINE {
                return Err(yebisu_bell_core::Error::Size("record line").into());
            }
        }
        Ok(bytes)
    }
}

fn count(events: &[Event]) -> u64 {
    u64::try_from(events.len()).unwrap_or(u64::MAX)
}

/// Every caller of a shared sync gets the error of that sync.
fn copy(error: &Error) -> Error {
    match error {
        Error::File {
            action,
            path,
            source,
        } => Error::File {
            action,
            path: path.clone(),
            source: source
                .raw_os_error()
                .map_or_else(|| source.kind().into(), io::Error::from_raw_os_error),
        },
        _ => Error::Stopped("the record"),
    }
}

/// Two writers would give the same number to two lines, and two origins on one
/// host would both hand answers to agents.
fn lock(folder: &StateDir) -> Result<File> {
    let path = folder.path().join(LOCK);
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false).mode(0o600);
    let file = paths::no_links(&mut options)
        .open(&path)
        .map_err(paths::failed("open", &path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            let source = io::Error::new(
                ErrorKind::ResourceBusy,
                "another yebisu-bell uses this state directory",
            );
            Err(paths::failed("lock", &path)(source))
        }
        Err(TryLockError::Error(error)) => Err(paths::failed("lock", &path)(error)),
    }
}

/// The open file, and how much of it is known to be on disk.
struct Current {
    name: String,
    path: PathBuf,
    file: File,
    synced: u64,
    /// A write failed, so there may be half a line after `synced`.
    suspect: bool,
}

struct Files {
    folder: StateDir,
    current: Option<Current>,
}

impl Files {
    fn open(&self, name: String) -> Result<Current> {
        let path = self.folder.path().join(&name);
        let mut options = OpenOptions::new();
        options.append(true).create(true).mode(0o600);
        let file = paths::no_links(&mut options)
            .open(&path)
            .map_err(paths::failed("open", &path))?;
        let found = file.metadata().map_err(paths::failed("read", &path))?;
        if !found.is_file() {
            return Err(paths::refused(
                "append to",
                &path,
                "it is not a regular file",
            ));
        }
        // A synced line in a file whose name is lost would be lost as well.
        self.folder.sync()?;
        Ok(Current {
            name,
            path,
            file,
            synced: found.len(),
            suspect: false,
        })
    }

    /// Appends and syncs. After an error nothing of `bytes` counts as written:
    /// the next call first cuts off what may be left of it.
    ///
    /// `month` names the file for new lines. An older name than the current one
    /// is ignored: the order of the names is the order of the lines, whatever
    /// the wall clock does.
    fn append(&mut self, bytes: &[u8], month: String) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let current = self.ready(month)?;
        let written = current
            .file
            .write_all(bytes)
            .and_then(|()| current.file.sync_data());
        match written {
            Ok(()) => {
                let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                current.synced = current.synced.saturating_add(length);
                Ok(())
            }
            Err(error) => {
                current.suspect = true;
                Err(paths::failed("append to", &current.path)(error))
            }
        }
    }

    /// The file for `month`, without the rest of a failed write.
    fn ready(&mut self, month: String) -> Result<&mut Current> {
        if let Some(current) = &mut self.current {
            repair(current).map_err(paths::failed("repair", &current.path))?;
        }
        let newer = self
            .current
            .as_ref()
            .is_none_or(|current| month > current.name);
        if newer {
            self.current = Some(self.open(month)?);
        }
        self.current.as_mut().ok_or(Error::Stopped("the record"))
    }
}

/// Cuts off the rest of a failed write, so its number can be used again.
fn repair(current: &mut Current) -> io::Result<()> {
    if current.suspect {
        current.file.set_len(current.synced)?;
        current.file.sync_data()?;
        current.suspect = false;
    }
    Ok(())
}

/// The name of the file for a moment: `2026-12.jsonl`, in UTC.
fn month(at_ms: u64) -> String {
    // Days to a civil date, after Howard Hinnant's `civil_from_days`, for days
    // since 1970. Four digits of a year keep the names in order.
    let days = (at_ms / 86_400_000).min(2_932_896) + 719_468;
    let era = days / 146_097;
    let day = days % 146_097;
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day_of_year = day - (365 * year + year / 4 - year / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let (month, next) = if shifted < 10 {
        (shifted + 3, 0)
    } else {
        (shifted - 9, 1)
    };
    format!(
        "{:04}-{month:02}{}",
        year + era * 400 + next,
        reader::EXTENSION
    )
}

#[cfg(test)]
mod tests;

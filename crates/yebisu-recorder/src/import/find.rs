//! Which files are session records, and opening them safely: below their
//! root, through no link, regular files only.

use super::{Agent, Mask, carry::shown_name, proof::digest};
use rustix::{
    fs::{AtFlags, Dir, FileType, Mode, OFlags, Stat, fstat, openat, statat},
    io::Errno,
};
use std::{
    borrow::Cow,
    ffi::{CStr, CString},
    fs::File,
    io,
    os::fd::{AsFd, OwnedFd},
    path::Path,
};
use yebisu_recall::model::Moment;

/// Directories below a root. Workflow sub-agents are at the fifth level.
const MAX_DEPTH: usize = 8;
/// Entries of one walk.
const MAX_ENTRIES: u64 = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Main,
    SubAgent,
    /// One tool's output that was too long for the record itself.
    Output,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Main => "session",
            Self::SubAgent => "sub_agent",
            Self::Output => "tool_output",
        }
    }
}

/// What tells whether a file changed since it was read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mark {
    pub inode: u64,
    pub size: u64,
    /// Nanoseconds since the epoch.
    pub changed: i64,
}

impl Mark {
    pub(super) fn of(stat: &Stat) -> Self {
        // The field types differ between Linux and macOS.
        #[allow(clippy::unnecessary_cast)]
        let (seconds, nanos) = (stat.st_mtime as i64, stat.st_mtime_nsec as i64);
        Self {
            inode: stat.st_ino,
            size: u64::try_from(stat.st_size).unwrap_or_default(),
            changed: seconds.saturating_mul(1_000_000_000).saturating_add(nanos),
        }
    }

    pub(super) fn moment(self) -> Moment {
        Moment(u64::try_from(self.changed / 1_000_000).unwrap_or_default())
    }

    /// This file, but not read to its end: no file is ever equal to it.
    pub(super) fn unfinished(self) -> Self {
        Self { changed: 0, ..self }
    }

    pub(super) fn is_unfinished(self) -> bool {
        self.changed == 0
    }

    /// Whether what was read may have been edited since, and not only added to:
    /// it changed without growing, or an editor put another file in its place.
    /// An edit that comes with new lines in the same file is not looked for,
    /// because then every new line would have the whole file read again; it
    /// shows only in the first KiB and in the last one or up to 1 MiB.
    pub(super) fn may_be_edited(self, now: Self) -> bool {
        let same_file = self.inode == now.inode;
        let grew = now.size > self.size;
        !(same_file && (grew || self == now || self.is_unfinished()))
    }
}

/// What a receiver may know of a file's place: masked, and without the project's
/// directory. Claude names that after the working directory, with other signs in
/// it, so that a secret there is not one the rules would know again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Names {
    pub address: String,
    pub thread: String,
    pub parent: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Found {
    pub agent: Agent,
    pub kind: Kind,
    /// The same for the same record for ever: Claude's path below its root,
    /// Codex's thread id, because Codex moves and compresses its files. Not
    /// masked, and never stored or told as it is.
    pub id: String,
    /// The agent's own id of the session or thread.
    pub thread: String,
    /// The id of the record that started this one, if the path says it.
    pub parent: Option<String>,
    pub names: Names,
    /// The path below the root.
    pub path: String,
    /// Compressed with zstd.
    pub packed: bool,
    pub mark: Mark,
}

impl Found {
    /// What the state calls this record.
    pub(super) fn key(&self) -> u64 {
        key(self.agent, &self.id)
    }

    /// Fills in what the receiver is told.
    pub(super) fn name(&mut self, mask: &dyn Mask) {
        let below = |id: &str| match (self.agent, id.split_once('/')) {
            (Agent::Claude, Some((_, below))) => shown_name(below, mask),
            _ => shown_name(id, mask),
        };
        self.names = Names {
            address: below(&self.id),
            thread: shown_name(&self.thread, mask),
            parent: self.parent.as_deref().map(below),
        };
    }

    /// The directory where Claude keeps this session's long tool outputs.
    pub(super) fn outputs(&self) -> Option<String> {
        let session = self.parent.as_deref().unwrap_or(&self.path);
        let session = session.strip_suffix(".jsonl")?;
        Some(format!("{session}/tool-results"))
    }
}

pub(super) fn key(agent: Agent, id: &str) -> u64 {
    digest(format!("{} {id}", agent.name()).as_bytes())
}

pub(super) struct Root {
    dir: OwnedFd,
    agent: Agent,
}

/// What a walk could not look at.
#[derive(Debug, Default)]
pub(super) struct Walk {
    entries: u64,
    /// Places where records may be that were not looked at.
    pub unseen: u64,
    /// One of them may hold a record that was seen before.
    pub partial: bool,
}

impl Walk {
    fn missed(&mut self) {
        self.unseen += 1;
        self.partial = true;
    }
}

impl Root {
    /// `None` when this agent was never used here. The root itself may be a
    /// link: people keep their settings elsewhere.
    pub(super) fn open(path: &Path, agent: Agent) -> io::Result<Option<Self>> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        match rustix::fs::open(path, flags, Mode::empty()) {
            Ok(dir) => Ok(Some(Self { dir, agent })),
            Err(Errno::NOENT | Errno::NOTDIR) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Calls `take` with every record file.
    pub(super) fn walk(&self, take: &mut dyn FnMut(Found)) -> Walk {
        let mut walk = Walk::default();
        match self.agent {
            Agent::Claude => self.below(&self.dir, "", 0, &mut walk, take),
            Agent::Codex => {
                for name in ["sessions", "archived_sessions"] {
                    match open_dir(&self.dir, name) {
                        Ok(dir) => self.below(&dir, name, 1, &mut walk, take),
                        Err(Errno::NOENT) => {}
                        Err(_) => walk.missed(),
                    }
                }
            }
        }
        walk
    }

    fn below(
        &self,
        dir: &OwnedFd,
        path: &str,
        depth: usize,
        walk: &mut Walk,
        take: &mut dyn FnMut(Found),
    ) {
        let Ok(entries) = Dir::read_from(dir) else {
            return walk.missed();
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return walk.missed();
            };
            walk.entries += 1;
            if walk.entries > MAX_ENTRIES {
                return walk.missed();
            }
            let name = entry.file_name().to_string_lossy();
            if matches!(&*name, "." | "..") {
                continue;
            }
            let below = if path.is_empty() {
                name.clone().into_owned()
            } else {
                format!("{path}/{name}")
            };
            // Most names are not records, and need no look.
            let record = classify(self.agent, &below);
            if record.is_none() && !may_hold(self.agent, &below) {
                continue;
            }
            let mut kind = entry.file_type();
            let mut mark = Mark::default();
            if record.is_some() || kind == FileType::Unknown {
                match look(dir, entry.file_name()) {
                    Ok(stat) => {
                        kind = FileType::from_raw_mode(stat.st_mode);
                        mark = Mark::of(&stat);
                    }
                    // Removed since it was listed.
                    Err(Errno::NOENT) => continue,
                    Err(_) => {
                        walk.missed();
                        continue;
                    }
                }
            }
            // The agents write no such names; one cannot be opened by its text.
            let is_named = matches!(name, Cow::Borrowed(_));
            match (kind, record) {
                (FileType::RegularFile, Some(mut found)) if is_named => {
                    if !found.packed || !has_plain(dir, &name) {
                        found.mark = mark;
                        take(found);
                    }
                }
                (FileType::Directory, _) if is_named && depth < MAX_DEPTH => {
                    self.descend(dir, &below, &name, depth, walk, take);
                }
                // Too deep, a name that is no text, a link or a pipe. What is
                // there was not seen before either.
                (FileType::Directory, _) | (_, Some(_)) => walk.unseen += 1,
                (FileType::Symlink, None) if leads_to_directory(dir, entry.file_name()) => {
                    walk.unseen += 1;
                }
                _ => {}
            }
        }
    }

    fn descend(
        &self,
        dir: &OwnedFd,
        path: &str,
        name: &str,
        depth: usize,
        walk: &mut Walk,
        take: &mut dyn FnMut(Found),
    ) {
        match open_dir(dir, name) {
            Ok(dir) => self.below(&dir, path, depth + 1, walk, take),
            // Removed since it was listed, or a link in its place.
            Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR) => {}
            Err(_) => walk.missed(),
        }
    }

    /// Opens a file by its path below the root. Every directory on the way is
    /// opened without following a link, so the file is inside the root. `None`
    /// when no regular file is there.
    pub(super) fn open_file(&self, path: &str) -> io::Result<Option<(File, Mark)>> {
        match self.open_at(path) {
            Ok(opened) => Ok(opened),
            Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR | Errno::INVAL) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn open_at(&self, path: &str) -> Result<Option<(File, Mark)>, Errno> {
        let mut dir: Option<OwnedFd> = None;
        let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
        for part in above.split('/').filter(|_| !above.is_empty()) {
            dir = Some(open_dir(dir.as_ref().unwrap_or(&self.dir), part)?);
        }
        // NONBLOCK: a pipe in the place of a file must not hold us.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = openat(
            dir.as_ref().unwrap_or(&self.dir),
            name,
            flags,
            Mode::empty(),
        )?;
        let stat = fstat(&file)?;
        let is_file = is(&stat, FileType::RegularFile);
        Ok(is_file.then(|| (File::from(file), Mark::of(&stat))))
    }
}

fn open_dir(at: impl AsFd, name: &str) -> Result<OwnedFd, Errno> {
    if matches!(name, "" | "." | "..") {
        return Err(Errno::INVAL);
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    openat(at, name, flags, Mode::empty())
}

fn look(dir: &OwnedFd, name: &CStr) -> Result<Stat, Errno> {
    statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
}

/// Whether a link is to a directory. Only that is asked; nothing behind a link
/// is ever opened.
fn leads_to_directory(dir: &OwnedFd, name: &CStr) -> bool {
    statat(dir, name, AtFlags::empty()).is_ok_and(|stat| is(&stat, FileType::Directory))
}

fn is(stat: &Stat, kind: FileType) -> bool {
    FileType::from_raw_mode(stat.st_mode) == kind
}

/// While Codex compresses a file both exist; the plain one is the newer.
fn has_plain(dir: &OwnedFd, name: &str) -> bool {
    name.strip_suffix(".zst")
        .and_then(|plain| CString::new(plain).ok())
        .is_some_and(|plain| look(dir, &plain).is_ok())
}

/// Whether records can be below this path. Claude keeps other things beside
/// them, notes of its memory among them.
fn may_hold(agent: Agent, path: &str) -> bool {
    let mut parts = path.split('/').skip(1);
    match (agent, parts.next(), parts.next()) {
        (Agent::Codex, ..) | (Agent::Claude, None, _) => true,
        (Agent::Claude, Some(session), None) => session != "memory",
        (Agent::Claude, _, Some(kind)) => matches!(kind, "subagents" | "tool-results"),
    }
}

/// What a path below a root is, by its shape alone.
fn classify(agent: Agent, path: &str) -> Option<Found> {
    match agent {
        Agent::Claude => claude(path),
        Agent::Codex => codex(path),
    }
}

fn claude(path: &str) -> Option<Found> {
    let parts: Vec<&str> = path.split('/').collect();
    let (kind, thread, parent) = match parts[..] {
        [_, file] => {
            let stem = file.strip_suffix(".jsonl")?;
            let is_agent = stem.starts_with("agent-");
            (
                if is_agent { Kind::SubAgent } else { Kind::Main },
                stem,
                None,
            )
        }
        [project, session, "subagents", .., file] => {
            let stem = file.strip_suffix(".jsonl")?;
            let agent = stem.strip_prefix("agent-")?;
            let parent = format!("{project}/{session}.jsonl");
            (Kind::SubAgent, agent, Some(parent))
        }
        [project, session, "tool-results", .., file] => {
            file.strip_suffix(".txt")
                .or_else(|| file.strip_suffix(".json"))?;
            let parent = format!("{project}/{session}.jsonl");
            (Kind::Output, session, Some(parent))
        }
        _ => return None,
    };
    (!thread.is_empty()).then(|| Found {
        agent: Agent::Claude,
        kind,
        id: path.to_owned(),
        thread: thread.to_owned(),
        parent,
        names: Names::default(),
        path: path.to_owned(),
        packed: false,
        mark: Mark::default(),
    })
}

/// `rollout-<date and time>-<thread id>.jsonl`, or the same with `.zst`.
fn codex(path: &str) -> Option<Found> {
    const ID: usize = 36;
    let file = path.rsplit('/').next()?;
    let plain = file.strip_suffix(".zst");
    let stem = plain
        .unwrap_or(file)
        .strip_suffix(".jsonl")?
        .strip_prefix("rollout-")?;
    let (date, id) = stem.split_at_checked(stem.len().checked_sub(ID)?)?;
    let is_date = date.ends_with('-')
        && date.len() > 1
        && date
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'T' | b':' | b'-'));
    let is_id = id
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'-'));
    (is_date && is_id).then(|| Found {
        agent: Agent::Codex,
        kind: Kind::Main,
        id: id.to_owned(),
        thread: id.to_owned(),
        parent: None,
        names: Names::default(),
        path: path.to_owned(),
        packed: plain.is_some(),
        mark: Mark::default(),
    })
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;

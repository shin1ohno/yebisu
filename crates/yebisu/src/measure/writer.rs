//! The files, on a thread of their own: one for each time that measuring is
//! turned on, in the folder that the Files app shows. They have a limit of
//! size, and the folder one of days and of number.
use super::line::{Head, Line, Ms};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::{Duration, SystemTime},
};

/// Lines that wait for the disk. Somebody who works makes a few a second.
pub(super) const QUEUE: usize = 1024;
/// A file holds some 50,000 lines: weeks of one person's touches.
pub(super) const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Files are kept this long, and this many; the oldest go when one begins.
pub(super) const KEPT: Duration = Duration::from_secs(30 * 24 * 3600);
pub(super) const MOST: usize = 100;
const PREFIX: &str = "measure-";
const ENDING: &str = ".jsonl";

pub(super) enum Message {
    /// Another file; lines of an older one that come after it are dropped.
    Begin {
        file: u64,
        head: Head,
    },
    Line {
        file: u64,
        at: Ms,
        line: Line,
    },
    /// Counts the files that are there.
    Look,
    /// Deletes every file. The open one ends: who goes on begins another.
    Delete,
}

/// What the thread tells of itself.
pub(super) struct Told {
    /// The files in the folder, `usize::MAX` until somebody looked.
    pub(super) files: AtomicUsize,
    /// The open file takes no more: it is full, or the disk refused.
    pub(super) over: AtomicBool,
    /// The disk refused.
    pub(super) failed: AtomicBool,
}

impl Default for Told {
    fn default() -> Self {
        Self {
            files: AtomicUsize::new(usize::MAX),
            over: AtomicBool::default(),
            failed: AtomicBool::default(),
        }
    }
}

pub(super) fn start(folder: PathBuf, told: Arc<Told>) -> io::Result<SyncSender<Message>> {
    let (sender, receiver) = sync_channel(QUEUE);
    std::thread::Builder::new()
        .name("yebisu-measure".into())
        .spawn(move || Writer::new(folder, told).run(&receiver))?;
    Ok(sender)
}

/// The files of this folder that are ours, the oldest first.
pub(super) fn files(folder: &Path) -> Vec<PathBuf> {
    let ours = |path: &PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(ENDING))
    };
    let found = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = found.map(|entry| entry.path()).filter(ours).collect();
    // Their names are their times.
    found.sort();
    found
}

struct Open {
    file: u64,
    begin: Ms,
    /// The head is written with the first line: a launch in which nothing
    /// happened leaves no file.
    head: Option<Head>,
    out: Option<File>,
    bytes: u64,
}

/// A file, or what a test has in its place.
trait Out: io::Write {
    /// Leaves the first `bytes` of it.
    fn cut(&mut self, bytes: u64) -> io::Result<()>;
}

impl Out for File {
    fn cut(&mut self, bytes: u64) -> io::Result<()> {
        self.set_len(bytes)
    }
}

/// Adds a line to what has `bytes` so far, and says how many more it has.
/// A disk without room takes a part of it: that part goes again, so that a
/// file is whole lines.
fn add(out: &mut impl Out, bytes: u64, line: &str) -> io::Result<u64> {
    let line = format!("{line}\n");
    // One call, so that a process that ends leaves whole lines too.
    if let Err(error) = out.write_all(line.as_bytes()) {
        let _ = out.cut(bytes);
        return Err(error);
    }
    Ok(line.len() as u64)
}

struct Writer {
    folder: PathBuf,
    told: Arc<Told>,
    open: Option<Open>,
}

impl Writer {
    fn new(folder: PathBuf, told: Arc<Told>) -> Self {
        Self {
            folder,
            told,
            open: None,
        }
    }

    fn run(mut self, receiver: &Receiver<Message>) {
        for message in receiver {
            if let Err(error) = self.take(message) {
                // Its kind alone: a path would name the device's folders.
                tracing::warn!(kind = ?error.kind(), "measuring ended");
                self.open = None;
                self.told.failed.store(true, Ordering::Release);
                self.told.over.store(true, Ordering::Release);
            }
        }
    }

    fn count(&self) {
        let files = files(&self.folder).len();
        self.told.files.store(files, Ordering::Release);
    }

    fn take(&mut self, message: Message) -> io::Result<()> {
        match message {
            Message::Begin { file, head } => {
                self.open = Some(Open {
                    file,
                    begin: head.begin,
                    head: Some(head),
                    out: None,
                    bytes: 0,
                });
            }
            Message::Line { file, at, line } => {
                if let Some(open) = self.open.as_mut().filter(|open| open.file == file) {
                    let end = matches!(line, Line::End);
                    if open.head.is_some() && !end {
                        self.create()?;
                    }
                    self.write(at, &line)?;
                    if end {
                        self.open = None;
                    }
                }
            }
            Message::Look => self.count(),
            Message::Delete => {
                self.open = None;
                for path in files(&self.folder) {
                    std::fs::remove_file(path)?;
                }
                self.count();
            }
        }
        Ok(())
    }

    /// Makes the file and writes what it begins with.
    fn create(&mut self) -> io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        self.tidy()?;
        let Some(open) = self.open.as_mut() else {
            return Ok(());
        };
        let Some(head) = open.head.take() else {
            return Ok(());
        };
        let local = chrono::DateTime::from_timestamp_millis(head.begin)
            .unwrap_or_default()
            .with_timezone(&chrono::Local);
        let name = format!("{PREFIX}{}", local.format("%Y-%m-%d-%H%M%S"));
        // Two in one second: the later one behind the other, also by name.
        let mut names = (1..).map(|n| match n {
            1 => format!("{name}{ENDING}"),
            n => format!("{name}-{n}{ENDING}"),
        });
        let out = loop {
            let Some(name) = names.next() else {
                return Err(io::ErrorKind::AlreadyExists.into());
            };
            let mut new = OpenOptions::new();
            match new
                .write(true)
                .create_new(true)
                .open(self.folder.join(name))
            {
                Ok(out) => break out,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        open.out = Some(out);
        self.put(&head.json().to_string())?;
        self.count();
        Ok(())
    }

    fn write(&mut self, at: Ms, line: &Line) -> io::Result<()> {
        let Some(open) = self.open.as_ref().filter(|open| open.out.is_some()) else {
            return Ok(());
        };
        let begin = open.begin;
        if open.bytes >= MAX_BYTES {
            self.put(&Line::Full.json(begin, at).to_string())?;
            self.open = None;
            self.told.over.store(true, Ordering::Release);
            return Ok(());
        }
        self.put(&line.json(begin, at).to_string())
    }

    fn put(&mut self, line: &str) -> io::Result<()> {
        let Some(open) = self.open.as_mut() else {
            return Ok(());
        };
        if let Some(out) = open.out.as_mut() {
            open.bytes += add(out, open.bytes, line)?;
        }
        Ok(())
    }

    /// Lets the files go that are too old or too many.
    fn tidy(&self) -> io::Result<()> {
        let mut kept = files(&self.folder);
        let old = |path: &PathBuf| {
            let changed = path.metadata().and_then(|of| of.modified());
            let age = changed.map(|at| SystemTime::now().duration_since(at).unwrap_or_default());
            age.is_ok_and(|age| age > KEPT)
        };
        // One more is about to be made.
        let many = (kept.len() + 1).saturating_sub(MOST);
        for path in kept.drain(..many) {
            std::fs::remove_file(path)?;
        }
        for path in kept.into_iter().filter(old) {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "writer_tests.rs"]
mod tests;

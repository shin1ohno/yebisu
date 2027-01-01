//! Measure: the app writes down when and where it was touched, and when
//! agents began and stopped waiting, so that its owner can compare the two
//! screens at real work (docs/ux-lab.md, "On the owner's iPad"). Off until
//! the owner turns it on in Settings › Sidebar, beside the choice of the
//! screen; while it is on, a mark at the upper edge says so (`view.rs`).
//!
//! **No text.** A line holds numbers and this program's own words (`line.rs`):
//! no name, host, folder, command, title or key. Of keys it is told that some
//! were pressed, up to four, because more would tell how long a text was.
//!
//! **Both screens alike.** The screen as before lists the statuses of a host
//! once a second, the new one as soon as the host tells of a change. Neither
//! decides a time here: every connection hears its host's events whatever is
//! drawn, and a status that only a list told of says since when it may have
//! been so (`waits.rs`). The moment of an answer is that of the last touch
//! that went to the agent, which no connection can delay (`hand.rs`).
//!
//! One `Recorder` serves the app, its connections' threads included. A worker
//! writes (`writer.rs`); its queue is bounded, and what it cannot take is
//! counted in the file.
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::SyncSender,
    },
    time::{SystemTime, UNIX_EPOCH},
};

mod hand;
mod line;
pub(crate) mod places;
pub(crate) mod view;
mod waits;
mod writer;

pub(crate) use hand::{key, mark, of_agent};
use line::{Head, Line, Ms};
pub(crate) use waits::Watch;
use writer::{Message, Told};

/// Where the files are, in the app's own documents.
#[cfg(target_os = "ios")]
const FOLDER: &str = "Documents/measure";

/// Milliseconds since 1970.
fn ms(at: SystemTime) -> Ms {
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    Ms::try_from(since.as_millis()).unwrap_or(Ms::MAX)
}

fn now() -> Ms {
    ms(SystemTime::now())
}

#[derive(Default)]
struct Inner {
    on: AtomicBool,
    told: Arc<Told>,
    /// The worker was asked how many files there are.
    looks: AtomicBool,
    /// Lines accepted so far: a run of keys ends when another line comes.
    lines: AtomicU64,
    /// Lines the full queue refused, and nobody was told of yet.
    lost: AtomicU64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    folder: Option<PathBuf>,
    sender: Option<SyncSender<Message>>,
    /// Of the open file; grows with each.
    file: u64,
    begin: Ms,
    /// The last number given to an agent in this file.
    agents: u32,
    hosts: BTreeMap<(String, String), waits::Host>,
}

/// The app's one recorder, from any thread. Off, it costs a look at a flag.
#[derive(Clone, Default)]
pub(crate) struct Recorder(Arc<Inner>);

static APP: LazyLock<Recorder> = LazyLock::new(Recorder::default);

// The app's own tests run beside each other in one process (`switch.rs`).
#[cfg(test)]
thread_local! {
    static OWN: Recorder = Recorder::default();
}

/// The recorder of this app.
pub(crate) fn here() -> Recorder {
    #[cfg(test)]
    if crate::shell::design::switch::is_shared() {
        return OWN.with(Clone::clone);
    }
    APP.clone()
}

/// Whether anything is written down now.
pub(crate) fn is_on() -> bool {
    here().is_on()
}

impl Recorder {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_on(&self) -> bool {
        self.0.on.load(Ordering::Acquire)
    }

    /// Whether measuring ended by itself: the file is full, or the disk
    /// refused it.
    pub(crate) fn is_over(&self) -> bool {
        self.is_on() && self.0.told.over.load(Ordering::Acquire)
    }

    pub(crate) fn has_failed(&self) -> bool {
        self.0.told.failed.load(Ordering::Acquire)
    }

    /// The files that are there, for whoever draws their number: `None` the
    /// first time, which makes the worker look.
    pub(crate) fn counted(&self) -> Option<usize> {
        let files = self.0.told.files.load(Ordering::Acquire);
        let known = files != usize::MAX;
        if !known && !self.0.looks.swap(true, Ordering::AcqRel) {
            self.look();
        }
        known.then_some(files)
    }

    fn lines(&self) -> u64 {
        self.0.lines.load(Ordering::Acquire)
    }

    /// Another folder than the app's documents, for tests and the lab.
    #[cfg(test)]
    pub(crate) fn write_to(&self, folder: PathBuf) {
        let mut state = self.state();
        state.folder = Some(folder);
        state.sender = None;
    }

    /// The thread that writes, started with the first need of it.
    fn worker(&self, state: &mut State) -> crate::Result<SyncSender<Message>> {
        if let Some(sender) = &state.sender {
            return Ok(sender.clone());
        }
        #[cfg(target_os = "ios")]
        if state.folder.is_none() {
            let home = std::env::var_os("HOME");
            state.folder = home.map(|home| PathBuf::from(home).join(FOLDER));
        }
        let folder = state.folder.clone().ok_or(crate::Error::MeasureFolder)?;
        let sender = writer::start(folder, self.0.told.clone())?;
        state.sender = Some(sender.clone());
        Ok(sender)
    }

    /// Begins a file, also when one is open: the owner's next round.
    fn begin(&self, head: Head) -> crate::Result<()> {
        self.end();
        let mut state = self.state();
        let sender = self.worker(&mut state)?;
        let file = state.file + 1;
        // The queue has room: nothing else is written while it is off.
        sender
            .try_send(Message::Begin { file, head })
            .map_err(|_| crate::Error::MeasureQueue)?;
        let hosts = std::mem::take(&mut state.hosts);
        state.file = file;
        state.begin = head.begin;
        state.agents = 0;
        // Who waits, and under which numbers, is told anew.
        state.hosts = hosts
            .into_iter()
            .map(|(name, host)| (name, host.anew()))
            .collect();
        self.0.told.over.store(false, Ordering::Release);
        self.0.told.failed.store(false, Ordering::Release);
        self.0.lost.store(0, Ordering::Release);
        self.0.on.store(true, Ordering::Release);
        Ok(())
    }

    /// Ends the open file.
    fn end(&self) {
        if self.0.on.swap(false, Ordering::AcqRel) {
            let mut state = self.state();
            self.put(&mut state, now(), Line::End);
        }
    }

    /// Asks the worker how many files there are.
    fn look(&self) {
        let mut state = self.state();
        if let Ok(sender) = self.worker(&mut state) {
            let _ = sender.try_send(Message::Look);
        }
    }

    /// Deletes every file. The open one ends with it.
    fn delete(&self) -> crate::Result<()> {
        self.0.on.store(false, Ordering::Release);
        let mut state = self.state();
        let sender = self.worker(&mut state)?;
        sender
            .try_send(Message::Delete)
            .map_err(|_| crate::Error::MeasureQueue)
    }

    fn write(&self, at: Ms, line: Line) {
        if self.is_on() {
            self.put(&mut self.state(), at, line);
        }
    }

    /// Hands a line to the worker and never waits for it.
    fn put(&self, state: &mut State, at: Ms, line: Line) {
        let Some(sender) = &state.sender else {
            return;
        };
        let file = state.file;
        let send = |line| sender.try_send(Message::Line { file, at, line }).is_ok();
        let lines = self.0.lost.swap(0, Ordering::AcqRel);
        if lines > 0 && !send(Line::Lost { lines }) {
            self.0.lost.fetch_add(lines + 1, Ordering::AcqRel);
            return;
        }
        if send(line) {
            self.0.lines.fetch_add(1, Ordering::AcqRel);
        } else {
            self.0.lost.fetch_add(1, Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
pub(crate) mod reading;
#[cfg(test)]
#[path = "measure/tests.rs"]
mod tests;

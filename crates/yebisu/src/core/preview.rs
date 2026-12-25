//! Live screens of terminals that are not open: the pane map and the peek.
//!
//! Every one attaches as an observer: it sees the screen at the size its
//! active viewer set, and never types, resizes or takes the focus, so looking
//! changes nothing on the computer. The panes of the tab on the screen are
//! already attached; the worker copies those here instead.
//!
//! The thread owns the attachments. The UI only says what it wants (latest
//! state) and reads the last screens. A preview that fails stays a plain tile
//! and never ends the session; nothing is attached while nothing is wanted.
use super::{observer::Observer, screen::Screen};
use crate::{live::Live, settings::pictures::Switch};
use sheprd_backend::{FrameData, Size, Terminal as _, TerminalId};
use sheprd_core_client::CoreBackend;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// The most terminals watched at once: each one's output crosses the link.
pub(crate) const WATCHED: usize = 8;
/// How often the sizes of the watched terminals are listed.
const SIZES: Duration = Duration::from_millis(500);
/// The screens are published at most this often.
const PUBLISH: Duration = Duration::from_millis(250);
/// Without a new request for this long, nobody looks any more.
const IDLE: Duration = Duration::from_secs(60);
/// How long one read of a quiet terminal waits.
const READ: Duration = Duration::from_millis(15);
/// How much of one terminal's output is read before the next one's turn.
const READS: usize = 64;
/// How often a waiting thread checks that the session ended.
const STOP_CHECK: Duration = Duration::from_millis(250);
/// How long dropping the guard waits for an attach in flight.
const JOIN_BOUND: Duration = Duration::from_millis(500);

/// The screen of one terminal as last seen.
#[derive(Clone, Debug)]
pub(crate) struct Preview {
    pub(crate) frame: Arc<FrameData>,
    /// Its program ended; this is its last screen.
    pub(crate) ended: bool,
}

/// The last screens by address.
#[derive(Clone, Debug, Default)]
pub(crate) struct Previews {
    pub(crate) screens: BTreeMap<String, Preview>,
    /// Those that could not be watched.
    pub(crate) failed: BTreeSet<String>,
}

#[derive(Default)]
struct State {
    /// The terminals to watch, and the ones of the tab on the screen.
    watch: Vec<String>,
    drawn: Vec<String>,
    asked: Option<Instant>,
    /// Counts the changed requests: each is another try for the failed ones.
    request: u64,
    copied: Option<Instant>,
    shown: Previews,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

/// What the UI wants to see and what there is, shared with the session's
/// threads. Latest state on both sides.
#[derive(Clone, Default)]
pub(crate) struct PreviewMailbox(Arc<Shared>);

impl PreviewMailbox {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for the screens of `watch`, and of `drawn` on the screen's own
    /// tab. Asked again while the map is open; nothing asked ends them all.
    pub(crate) fn want(&self, mut watch: Vec<String>, drawn: Vec<String>) {
        watch.truncate(WATCHED);
        let mut state = self.lock();
        let none = watch.is_empty() && drawn.is_empty();
        state.asked = (!none).then(Instant::now);
        if state.watch == watch && state.drawn == drawn {
            return;
        }
        state
            .shown
            .screens
            .retain(|address, _| watch.contains(address) || drawn.contains(address));
        // Another try for the ones that failed.
        state.shown.failed.clear();
        state.request += 1;
        state.watch = watch;
        state.drawn = drawn;
        state.copied = None;
        self.0.changed.notify_all();
    }

    /// The last screens; empty while nothing is wanted.
    pub(crate) fn latest(&self) -> Previews {
        self.lock().shown.clone()
    }

    /// The worker's own screens of the tab it draws. Copied while the UI
    /// wants them, at most every `PUBLISH`.
    pub(super) fn offer(&self, ids: &[TerminalId], screens: &[Screen]) -> bool {
        let mut state = self.lock();
        if state.drawn.is_empty() || state.copied.is_some_and(|at| at.elapsed() < PUBLISH) {
            return false;
        }
        state.copied = Some(Instant::now());
        let mut copied = false;
        for (id, screen) in ids.iter().zip(screens) {
            if let Some(frame) = &screen.frame
                && state.drawn.iter().any(|address| address == id.as_str())
            {
                let known = state.shown.screens.get(id.as_str());
                if known
                    .is_some_and(|known| known.ended == screen.ended && same(&known.frame, frame))
                {
                    continue;
                }
                let preview = Preview {
                    frame: Arc::new(frame.clone()),
                    ended: screen.ended,
                };
                state.shown.screens.insert(id.as_str().to_owned(), preview);
                copied = true;
            }
        }
        copied
    }

    /// The request now and the terminals it watches. `busy` says that the caller has output to
    /// read; without it this waits for a new request, at most `STOP_CHECK`.
    fn wanted(&self, busy: bool) -> (u64, Vec<String>) {
        let mut state = self.lock();
        if !busy {
            state = self
                .0
                .changed
                .wait_timeout(state, STOP_CHECK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if state.asked.is_none_or(|asked| asked.elapsed() >= IDLE) {
            state.watch.clear();
            state.drawn.clear();
            state.shown = Previews::default();
        }
        (state.request, state.watch.clone())
    }

    fn publish(&self, address: &str, preview: Preview) {
        let mut state = self.lock();
        if state.watch.iter().any(|wanted| wanted == address) {
            state.shown.failed.remove(address);
            state.shown.screens.insert(address.to_owned(), preview);
        }
    }

    fn fail(&self, address: &str) {
        let mut state = self.lock();
        if state.watch.iter().any(|wanted| wanted == address) {
            state.shown.failed.insert(address.to_owned());
        }
    }
}

fn same(a: &FrameData, b: &FrameData) -> bool {
    a.width == b.width && a.height == b.height && a.cells == b.cells && a.cursor == b.cursor
}

/// One watched terminal.
struct Watched {
    terminal: Observer,
    screen: Screen,
    /// It has a screen that was not published yet.
    fresh: bool,
}

/// The running previews. Dropping it ends every attachment and joins the
/// thread within `JOIN_BOUND`.
pub(crate) struct PreviewThread {
    stop: Arc<AtomicBool>,
    mailbox: PreviewMailbox,
    ended: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl PreviewThread {
    pub(crate) fn start(
        backend: &CoreBackend,
        mailbox: PreviewMailbox,
        inbox: Arc<Mutex<Live>>,
        session_stop: Arc<AtomicBool>,
        pictures: Switch,
    ) -> std::io::Result<Self> {
        let backend = backend.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let own = stop.clone();
        let (ended_tx, ended) = mpsc::channel::<()>();
        let stopped = move || own.load(Ordering::Acquire) || session_stop.load(Ordering::Acquire);
        let shared = mailbox.clone();
        let thread = std::thread::Builder::new()
            .name("yebisu-core-preview".into())
            .spawn(move || {
                let _ended = ended_tx;
                run(&backend, &shared, &inbox, &stopped, &pictures);
            })?;
        Ok(Self {
            stop,
            mailbox,
            ended,
            thread: Some(thread),
        })
    }
}

impl Drop for PreviewThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.mailbox.want(Vec::new(), Vec::new());
        match self.ended.recv_timeout(JOIN_BOUND) {
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(()) => {
                if let Some(thread) = self.thread.take()
                    && thread.join().is_err()
                {
                    tracing::warn!("Herdr 2 previews panicked");
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                tracing::warn!("Herdr 2 preview still attaching; left to end on its own");
            }
        }
    }
}

fn run(
    backend: &CoreBackend,
    mailbox: &PreviewMailbox,
    inbox: &Mutex<Live>,
    stopped: &dyn Fn() -> bool,
    pictures: &Switch,
) {
    let mut watched = BTreeMap::<String, Watched>::new();
    let mut failed = BTreeSet::<String>::new();
    let mut published = None::<Instant>;
    let mut attaching = false;
    let mut request = 0;
    let mut listed = Instant::now();
    while !stopped() {
        let busy = attaching || watched.values().any(|preview| !preview.screen.ended);
        let (now, wanted) = mailbox.wanted(busy);
        // Dropping an attachment detaches it.
        watched.retain(|address, _| wanted.contains(address));
        if std::mem::replace(&mut request, now) != now {
            failed.clear();
        }
        // One attach a pass, so the open ones keep moving.
        let next = wanted
            .iter()
            .find(|address| !watched.contains_key(*address) && !failed.contains(*address));
        attaching = next.is_some();
        if let Some(address) = next {
            match watch(backend, address) {
                Ok(terminal) => {
                    let screen = Screen::default();
                    let new = Watched {
                        terminal,
                        screen,
                        fresh: false,
                    };
                    watched.insert(address.clone(), new);
                }
                Err(error) => {
                    tracing::debug!(%error, %address, "Herdr 2 preview not attached");
                    failed.insert(address.clone());
                    mailbox.fail(address);
                    redraw(inbox);
                }
            }
        }
        if listed.elapsed() >= SIZES && !watched.is_empty() {
            follow(backend, &mut watched);
            listed = Instant::now();
        }
        let mut gone = Vec::new();
        for (address, preview) in &mut watched {
            if let Err(error) = read(preview, pictures) {
                tracing::debug!(%error, %address, "Herdr 2 preview ended");
                gone.push(address.clone());
            }
        }
        for address in gone {
            watched.remove(&address);
            mailbox.fail(&address);
            failed.insert(address);
        }
        let due = published.is_none_or(|at| at.elapsed() >= PUBLISH);
        if due && watched.values().any(|preview| preview.fresh) {
            published = Some(Instant::now());
            for (address, preview) in &mut watched {
                if std::mem::take(&mut preview.fresh)
                    && let Some(frame) = &preview.screen.frame
                {
                    let shown = Preview {
                        frame: Arc::new(frame.clone()),
                        ended: preview.screen.ended,
                    };
                    mailbox.publish(address, shown);
                }
            }
            redraw(inbox);
        }
    }
}

fn redraw(inbox: &Mutex<Live>) {
    if let Ok(mut live) = inbox.lock() {
        live.dirty = true;
    }
}

/// Watches a terminal: the host says its size. No history: a preview is the
/// screen of now.
fn watch(backend: &CoreBackend, address: &str) -> crate::Result<Observer> {
    let id = TerminalId::new(address.to_owned())?;
    Ok(Observer::attach(
        backend,
        id.as_str(),
        Size::new(80, 24)?,
        0,
    )?)
}

/// One list says the size of every watched terminal. One that failed leaves
/// them as they are; a lost connection ends the attachments too.
fn follow(backend: &CoreBackend, watched: &mut BTreeMap<String, Watched>) {
    let Ok(list) = backend.core().list(false) else {
        return;
    };
    for terminal in &list.terminals {
        if let Some(preview) = watched.get_mut(&terminal.address)
            && let Ok(size) = Size::new(terminal.cols, terminal.rows)
            && let Err(error) = preview.terminal.follow(size)
        {
            tracing::debug!(%error, address = %terminal.address, "Herdr 2 preview size");
        }
    }
}

/// Reads what one terminal sent, bounded so that a busy one does not hold
/// the others.
fn read(preview: &mut Watched, pictures: &Switch) -> crate::Result<()> {
    if preview.screen.ended {
        return Ok(());
    }
    for pass in 0..READS {
        let wait = if pass == 0 { READ } else { Duration::ZERO };
        let updates = preview.terminal.next(wait)?;
        if updates.is_empty() {
            break;
        }
        for mut update in updates {
            if pictures.on() {
                super::pictures::hide_placeholders(&mut update);
            }
            preview.screen.apply(update);
        }
        preview.fresh = true;
    }
    Ok(())
}

/// The mailbox of the session `lists` belongs to.
pub(super) fn mailbox(lists: &super::SessionList) -> PreviewMailbox {
    lists
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .previews
        .clone()
}

impl super::Session {
    /// The screens the pane map and the peek show (`PreviewMailbox::want`).
    pub(crate) fn previews(&self) -> PreviewMailbox {
        mailbox(&self.sessions)
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;

//! What a waiting agent asks, read from its terminal without opening it, and
//! the checked way to answer it there.
//!
//! herdr-core reports that an agent is blocked, not what its choices are. A
//! thread of its own attaches as an observer (which never resizes the
//! program), reads one screen and lets go. An answer attaches once more,
//! compares the question with the one the user read, and only then types: an
//! agent that asks something else by now gets nothing. After typing it looks
//! whether the question went away, so that "sent" never hides an agent that
//! still waits.
//!
//! Terminal text is untrusted: rows are bounded and free of control
//! characters, `parse` offers only keys that a real prompt at the bottom of
//! the screen names, and a key is only ever sent for a choice of the
//! question it came with.
use super::{screen::Screen, status::StatusMailbox};
use crate::live::Live;
use gpui::{KeyDownEvent, Keystroke, Modifiers};
use sheprd_backend::{Backend as _, FrameData, Role, Size, Terminal as _, TerminalId};
use sheprd_client::{protocol::ClientPaneInputEvent, text::safe_text};
use sheprd_core_client::{
    CoreBackend, CoreTerminal,
    wire::{StatusState, Terminal},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod dialog;
mod facts;
mod parse;
mod risk;
mod rows;
mod shell;
mod short;
mod together;
pub(crate) use facts::{Facts, Note};
pub(crate) use parse::{Ask, Choice, Press, Shown, names_a_tool, parse as parse_screen};
pub(crate) use risk::Risk;
pub(crate) use rows::Written;
pub(crate) use short::without_hint;
pub(crate) use together::Together;

/// The most characters read of one row, or of one wrapped line.
const COLUMNS: usize = 1000;
/// `SOFT_WRAP` of a row's last cell: the terminal wrapped the line there.
const WRAPPED: u16 = 1 << 9;
/// How often the thread looks for agents that began to wait.
const LOOK: Duration = Duration::from_millis(100);
/// A question on screen is read again this often; one per look.
const REFRESH: Duration = Duration::from_secs(3);
/// The longest wait for a terminal's first screen.
pub(super) const PAINT: Duration = Duration::from_secs(3);
/// A screen is complete when nothing came for this long.
const QUIET: Duration = Duration::from_millis(40);
/// How long a screen that never rests is followed.
const RESTLESS: Duration = Duration::from_millis(400);
/// How long a typed key may take to change the screen.
const EFFECT: Duration = Duration::from_millis(1500);
/// An agent still reported as waiting this long after an answer asks again:
/// two status polls have passed.
const STILL: Duration = Duration::from_millis(2500);

const CHANGED: &str = "The question changed; read it again";
const NOTHING: &str = "The key was typed, but the question is still there";
const NO_ECHO: &str = "The prompt did not take the key; open the agent";
const NOT_SENT: &str = "The connection was too slow; nothing was typed";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Sending,
    Delivered,
    Refused(String),
}

/// How far an answer got, and the question it was for.
struct Answer {
    sent: Sent,
    to: Ask,
    at: Instant,
}

#[derive(Default)]
struct Slot {
    ask: Option<(Ask, Instant)>,
    answer: Option<Answer>,
}

impl Slot {
    fn is_sending(&self) -> bool {
        let answer = self.answer.as_ref();
        answer.is_some_and(|answer| answer.sent == Sent::Sending)
    }
}

#[derive(Default)]
struct Slots {
    of: BTreeMap<String, Slot>,
    /// The thread that reads the questions, while the design that is drawn
    /// shows any. Set, it ends.
    reader: Option<Arc<AtomicBool>>,
}

impl Slots {
    fn note(&mut self, address: &str, ask: Ask, now: Instant) -> bool {
        let slot = self.of.entry(address.to_owned()).or_default();
        // Answered, and it waits again: with another question, or with the
        // same one for so long that the answer cannot be on its way.
        let again = slot.answer.as_ref().is_some_and(|answer| {
            answer.sent == Sent::Delivered
                && (now.saturating_duration_since(answer.at) >= STILL
                    || (!ask.choices.is_empty() && !ask.same(&answer.to)))
        });
        if again {
            slot.answer = None;
        }
        let known = slot.ask.replace((ask.clone(), now));
        again || known.is_none_or(|(known, _)| known != ask)
    }
}

/// The questions of one session, latest state only.
#[derive(Clone, Default)]
pub(crate) struct Asks(Arc<Mutex<Slots>>);

impl Asks {
    fn lock(&self) -> MutexGuard<'_, Slots> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn get(&self, address: &str) -> Option<Ask> {
        let slots = self.lock();
        let slot = slots.of.get(address)?;
        slot.ask.as_ref().map(|(ask, _)| ask.clone())
    }

    pub(crate) fn sent(&self, address: &str) -> Option<Sent> {
        let slots = self.lock();
        let slot = slots.of.get(address)?;
        slot.answer.as_ref().map(|a| a.sent.clone())
    }

    /// Reads the questions on a live connection while the design that is
    /// drawn shows them, and stops when it does not. Called once the
    /// connection stands and when another design is drawn, on two threads:
    /// both look at the design and at the connection under the lock, so the
    /// later of the two has seen what the earlier did. `link` is `None` before
    /// the connection stands.
    ///
    /// Nothing that was read before stays: it was read for cards that are
    /// gone. Only an answer on its way goes on, whoever draws its agent.
    pub(super) fn follow_design(&self, link: impl FnOnce() -> Option<Link>) -> std::io::Result<()> {
        let mut slots = self.lock();
        // Measuring tells what is asked on both screens (`measure/view.rs`).
        let wanted = crate::shell::design::current().reads_questions() || crate::measure::is_on();
        if wanted == slots.reader.is_some() {
            return Ok(());
        }
        slots.of.retain(|_, slot| {
            slot.ask = None;
            slot.is_sending()
        });
        if let Some(over) = slots.reader.take() {
            over.store(true, Ordering::Release);
            return Ok(());
        }
        let Some(link) = link() else {
            return Ok(());
        };
        let over = Arc::new(AtomicBool::new(false));
        start(link, self.clone(), over.clone())?;
        slots.reader = Some(over);
        Ok(())
    }

    /// Notes a screen just read; whether anything a card shows changed.
    fn note(&self, address: &str, ask: Ask, now: Instant) -> bool {
        self.lock().note(address, ask, now)
    }

    /// `note`, unless the reader that read it is over by now.
    fn note_of(&self, over: &AtomicBool, address: &str, ask: Ask) -> bool {
        let mut slots = self.lock();
        !over.load(Ordering::Acquire) && slots.note(address, ask, Instant::now())
    }

    /// The terminal to read next: one never read, then one answered a moment
    /// ago, then the one read longest ago. Forgets who waits no more.
    fn next(&self, blocked: &[String], now: Instant) -> Option<String> {
        let slots = &mut self.lock().of;
        slots.retain(|address, slot| slot.is_sending() || blocked.contains(address));
        let read = |address: &String| slots.get(address)?.ask.as_ref().map(|(_, at)| *at);
        if let Some(unread) = blocked.iter().find(|address| read(address).is_none()) {
            return Some(unread.clone());
        }
        let due = |address: &&String| {
            let after = |at: Instant| now.saturating_duration_since(at);
            let answer = slots.get(*address).and_then(|slot| slot.answer.as_ref());
            let every = match answer.map(|answer| &answer.sent) {
                Some(Sent::Sending) => return false,
                Some(Sent::Delivered) => LOOK * 3,
                _ => REFRESH,
            };
            read(address).is_some_and(|at| after(at) >= every)
        };
        let oldest = blocked
            .iter()
            .filter(due)
            .min_by_key(|address| read(address));
        oldest.cloned()
    }

    fn settle(&self, address: &str, sent: Sent) {
        let mut slots = self.lock();
        let slot = slots.of.get_mut(address);
        if let Some(answer) = slot.and_then(|slot| slot.answer.as_mut()) {
            answer.sent = sent;
            answer.at = Instant::now();
        }
    }

    /// Types `choice` for the question the user read, on a thread of its own.
    /// A second tap while one is on its way does nothing.
    pub(super) fn answer(
        &self,
        backend: CoreBackend,
        inbox: Arc<Mutex<Live>>,
        address: String,
        (read, choice): (Ask, Choice),
    ) -> std::io::Result<()> {
        {
            let mut slots = self.lock();
            let slot = slots.of.entry(address.clone()).or_default();
            if slot.is_sending() {
                return Ok(());
            }
            slot.answer = Some(Answer {
                sent: Sent::Sending,
                to: read.clone(),
                at: Instant::now(),
            });
        }
        let asks = self.clone();
        let failed = (self.clone(), address.clone());
        let typing = std::thread::Builder::new()
            .name("yebisu-core-answer".into())
            .spawn(move || {
                let delivered = || {
                    asks.settle(&address, Sent::Delivered);
                    mark(&inbox);
                };
                let why = match type_answer(&backend, &address, (&read, &choice), delivered) {
                    Ok(Typed::Done) => return,
                    Ok(Typed::Changed(now)) => {
                        asks.note(&address, now, Instant::now());
                        CHANGED.to_owned()
                    }
                    Ok(Typed::Not(why)) => why.to_owned(),
                    // A refusal carries the host's own words.
                    Err(error) => safe_text(&error.to_string(), 160),
                };
                asks.settle(&address, Sent::Refused(why));
                mark(&inbox);
            });
        if let Err(error) = &typing {
            let (asks, address) = failed;
            asks.settle(&address, Sent::Refused(error.to_string()));
        }
        typing.map(drop)
    }
}

pub(super) fn mark(inbox: &Mutex<Live>) {
    if let Ok(mut live) = inbox.lock() {
        live.dirty = true;
    }
}

/// The terminal at `address`, and the folder its program runs in.
pub(super) fn attach(
    backend: &CoreBackend,
    address: &str,
    role: Role,
) -> crate::Result<(CoreTerminal, Option<String>)> {
    // Its own size, so that the program is never made to draw again, and
    // only its screen: the 10,000 lines above it are not part of a question.
    let terminal = backend.core().get(address)?;
    let size = Size::new(terminal.cols.max(1), terminal.rows.max(1))?;
    let folder = folder(&terminal);
    let backend = backend.clone().with_attach_history(0);
    let terminal = backend.attach(&TerminalId::new(address)?, size, role)?;
    Ok((terminal, folder))
}

/// The folder of the program that runs in a terminal, or of the shell it was
/// started from. A path that cannot be shown as it is counts as none.
fn folder(terminal: &Terminal) -> Option<String> {
    let program = terminal.foreground.as_ref().map(|program| &program.cwd);
    let folder = program.filter(|folder| !folder.is_empty());
    let folder = folder.unwrap_or(&terminal.cwd);
    let shown = safe_text(folder, COLUMNS);
    (folder.starts_with('/') && shown == *folder).then_some(shown)
}

/// Follows the terminal until its screen rests, at most `limit` for the
/// first one. `None` when nothing was drawn.
fn follow(
    terminal: &mut CoreTerminal,
    screen: &mut Screen,
    limit: Duration,
) -> crate::Result<Option<Ask>> {
    let start = Instant::now();
    let mut drawn: Option<Instant> = None;
    loop {
        let wait = if drawn.is_some() { QUIET } else { LOOK };
        let updates = terminal.next(wait)?;
        let quiet = updates.is_empty();
        for update in updates {
            screen.apply(update);
        }
        match drawn {
            _ if screen.ended => return Ok(None),
            Some(first) if quiet || first.elapsed() >= RESTLESS => break,
            None if screen.frame.is_some() => drawn = Some(Instant::now()),
            None if start.elapsed() >= limit => return Ok(None),
            _ => {}
        }
    }
    Ok(screen.frame.as_ref().map(ask))
}

enum Typed {
    Done,
    /// The terminal asks something else now; nothing was typed.
    Changed(Ask),
    Not(&'static str),
}

/// Writes one event; false when it certainly did not leave this device.
fn write(terminal: &mut CoreTerminal, event: &ClientPaneInputEvent) -> crate::Result<bool> {
    let Some(gate) = terminal.input_gated(event)? else {
        return Ok(false);
    };
    let start = Instant::now();
    while !gate.is_finished() && start.elapsed() < PAINT {
        std::thread::sleep(Duration::from_millis(5));
    }
    // Too late to be meant: a key that is still queued must not go out later.
    Ok(gate.cancel() != sheprd_core_client::Delivery::Dropped)
}

fn key(name: &str) -> Option<ClientPaneInputEvent> {
    let event = KeyDownEvent {
        keystroke: Keystroke {
            key: name.into(),
            modifiers: Modifiers::default(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    };
    crate::terminal::key_input(&event, true)
}

/// Types the answer when the terminal still asks what the user read, calls
/// `delivered`, and then looks whether the question went away.
fn type_answer(
    backend: &CoreBackend,
    address: &str,
    (read, choice): (&Ask, &Choice),
    delivered: impl Fn(),
) -> crate::Result<Typed> {
    let (mut terminal, folder) = attach(backend, address, Role::Active)?;
    let mut screen = Screen::default();
    let now = follow(&mut terminal, &mut screen, PAINT)?.ok_or(crate::Error::CoreState)?;
    if !read.same(&now) {
        return Ok(Typed::Changed(Ask { folder, ..now }));
    }
    let text = || Some(ClientPaneInputEvent::TextCommit(choice.key.clone()));
    let event = match choice.press {
        Press::Key | Press::Line => text(),
        Press::Return => key("enter"),
        Press::Escape => key("escape"),
    };
    let before = whole(&screen);
    let event = event.ok_or(crate::Error::CoreState)?;
    if !write(&mut terminal, &event)? {
        return Ok(Typed::Not(NOT_SENT));
    }
    if choice.press == Press::Line {
        // Return goes only into the prompt that shows the typed key and
        // nothing else new: a program that takes a single key has gone on,
        // and Return would answer whatever it asks next.
        let echoed = format!("{before}{}", choice.key);
        if !changes(&mut terminal, &mut screen, |now| whole(now) != before)? {
            return Ok(Typed::Not(NO_ECHO));
        }
        if whole(&screen) == echoed {
            let enter = key("enter").ok_or(crate::Error::CoreState)?;
            if !write(&mut terminal, &enter)? {
                return Ok(Typed::Not(NOT_SENT));
            }
        }
    }
    delivered();
    let gone = |now: &Screen| now.frame.as_ref().is_none_or(|f| !ask(f).same(read));
    match changes(&mut terminal, &mut screen, gone) {
        Ok(false) => Ok(Typed::Not(NOTHING)),
        // The key was written; what the link did after that is not its fault.
        Ok(true) | Err(_) => Ok(Typed::Done),
    }
}

/// Follows the terminal until `done`, at most `EFFECT` long.
fn changes(
    terminal: &mut CoreTerminal,
    screen: &mut Screen,
    done: impl Fn(&Screen) -> bool,
) -> crate::Result<bool> {
    let start = Instant::now();
    while start.elapsed() < EFFECT {
        for update in terminal.next(QUIET)? {
            screen.apply(update);
        }
        if screen.ended || done(screen) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Every character of the screen, without white space.
fn whole(screen: &Screen) -> String {
    let rows = screen.frame.as_ref().map(rows).unwrap_or_default();
    let text = rows.iter().flat_map(|row| row.chars());
    text.filter(|c| !c.is_whitespace()).collect()
}

/// What a card may answer. A question of which its terminal hides a part is
/// answered there: nobody can read all of it from here.
fn ask(frame: &FrameData) -> Ask {
    let mut ask = parse::parse(&rows(frame), usize::from(frame.width));
    if ask.hidden {
        ask.choices.clear();
    }
    ask
}

/// The lines of a frame as text: rows the terminal wrapped are one line, and
/// the second half of a wide cell is skipped.
pub(super) fn rows(frame: &FrameData) -> Vec<String> {
    let width = usize::from(frame.width).max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut wrapped = false;
    for row in frame.cells.chunks(width) {
        let cells = row.iter().filter(|cell| !cell.skip);
        let text: String = cells
            .map(|cell| match cell.symbol.as_str() {
                "" => " ",
                symbol => symbol,
            })
            .collect();
        let text = safe_text(&text, COLUMNS);
        match lines
            .last_mut()
            .filter(|line| wrapped && line.len() < COLUMNS)
        {
            Some(line) => line.push_str(&text),
            None => lines.push(text),
        }
        wrapped = row.last().is_some_and(|cell| cell.modifier & WRAPPED != 0);
    }
    for line in &mut lines {
        line.truncate(line.trim_end().len());
    }
    lines
}

/// What a reader needs of its session.
pub(super) struct Link {
    pub(super) backend: CoreBackend,
    pub(super) statuses: StatusMailbox,
    pub(super) inbox: Arc<Mutex<Live>>,
    /// The session ends.
    pub(super) stop: Arc<AtomicBool>,
}

/// Reads the questions of the agents `statuses` reports as blocked, until
/// `stop` or `over` is set. The guard-free thread ends with the session:
/// every call it makes fails once the worker has disconnected.
fn start(link: Link, asks: Asks, over: Arc<AtomicBool>) -> std::io::Result<()> {
    let Link {
        backend,
        statuses,
        inbox,
        stop,
    } = link;
    let look = move || {
        while !stop.load(Ordering::Acquire) && !over.load(Ordering::Acquire) {
            let blocked = |status: &sheprd_core_client::CoreStatus| {
                let state = status.status.as_ref().map(|status| status.state);
                state == Some(StatusState::Blocked)
            };
            let listed = statuses.latest().unwrap_or_default().into_iter();
            let waiting: Vec<String> = listed.filter(blocked).map(|s| s.address).collect();
            let Some(address) = asks.next(&waiting, Instant::now()) else {
                std::thread::sleep(LOOK);
                continue;
            };
            let read =
                attach(&backend, &address, Role::Observer).and_then(|(mut terminal, folder)| {
                    let ask = follow(&mut terminal, &mut Screen::default(), PAINT)?;
                    Ok(ask.map(|ask| Ask { folder, ..ask }))
                });
            match read {
                Ok(Some(ask)) => {
                    if asks.note_of(&over, &address, ask) {
                        mark(&inbox);
                    }
                }
                // It ended or was answered meanwhile; the next list says so.
                Ok(None) | Err(_) => std::thread::sleep(LOOK),
            }
        }
    };
    std::thread::Builder::new()
        .name("yebisu-core-asks".into())
        .spawn(look)
        .map(drop)
}

impl super::Session {
    /// Another design is drawn: what only it needs of this connection begins
    /// or ends, and the connection stays. One that is still being dialed
    /// looks itself once it stands.
    pub(crate) fn follow_design(&self) {
        let link = || {
            Some(Link {
                backend: self.connection.get()?.clone(),
                statuses: self.statuses.clone(),
                inbox: self.inbox.clone(),
                stop: self.stop.clone(),
            })
        };
        if let Err(error) = self.asks.follow_design(link) {
            tracing::warn!(%error, "Herdr 2 questions");
        }
    }

    /// What the waiting agent at `address` asks, once it was read.
    pub(crate) fn ask(&self, address: &str) -> Option<Ask> {
        self.asks.get(address)
    }

    /// How far the last answer to `address` got.
    pub(crate) fn answered(&self, address: &str) -> Option<Sent> {
        self.asks.sent(address)
    }

    /// Answers the question the user read at `address` with its choice `key`.
    pub(crate) fn answer(&self, address: &str, read: Ask, key: &str) -> crate::Result<()> {
        let backend = self.connection.get().cloned();
        let backend = backend.ok_or(crate::Error::CoreState)?;
        let choice = read.choices.iter().find(|choice| choice.key == key);
        let choice = choice.cloned().ok_or(crate::Error::CoreState)?;
        let address = address.to_owned();
        self.asks
            .answer(backend, self.inbox.clone(), address, (read, choice))?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;

//! What a waiting agent asks, read from its terminal without opening it, and
//! the checked way to answer it there.
//!
//! herdr-core reports that an agent is blocked, not what its choices are. A
//! thread of its own attaches as an observer (which never resizes the
//! program), reads one screen and lets go. An answer attaches once more,
//! compares the screen with the one the user read, and only then types: an
//! agent that asks something else by now gets nothing.
//!
//! Terminal text is untrusted: it is cut to `LINES` lines of `COLUMNS`
//! characters without control characters, and a choice is only ever sent as
//! the key its own line names.
use super::status::StatusMailbox;
use crate::live::Live;
use sheprd_backend::{
    Backend as _, FrameData, Role, Size, SurfaceUpdate, Terminal as _, TerminalId,
};
use sheprd_client::{protocol::ClientPaneInputEvent, text::safe_text};
use sheprd_core_client::{CoreBackend, CoreTerminal, wire::StatusState};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const LINES: usize = 14;
const COLUMNS: usize = 160;
const CHOICES: usize = 9;
/// How often the thread looks for agents that began to wait.
const LOOK: Duration = Duration::from_millis(100);
/// A question on screen is read again this often; one per look.
const REFRESH: Duration = Duration::from_secs(3);
/// The longest wait for a terminal's first screen.
pub(super) const PAINT: Duration = Duration::from_secs(3);

/// One answer the terminal offers: the key to press and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) key: String,
    pub(crate) label: String,
}

/// A question as its terminal shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    /// The last lines above the choices, without blank ones.
    pub(crate) lines: Vec<String>,
    pub(crate) choices: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Sending,
    Delivered,
    Refused(String),
}

#[derive(Default)]
struct Slots {
    asks: BTreeMap<String, (Ask, Instant)>,
    sent: BTreeMap<String, Sent>,
}

/// The questions of one session, latest state only.
#[derive(Clone, Default)]
pub(crate) struct Asks(Arc<Mutex<Slots>>);

impl Asks {
    fn lock(&self) -> MutexGuard<'_, Slots> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn get(&self, address: &str) -> Option<Ask> {
        self.lock().asks.get(address).map(|(ask, _)| ask.clone())
    }

    pub(crate) fn sent(&self, address: &str) -> Option<Sent> {
        self.lock().sent.get(address).cloned()
    }

    /// Types `key` for the question the user read, on a thread of its own.
    pub(super) fn answer(
        &self,
        backend: CoreBackend,
        inbox: Arc<Mutex<Live>>,
        address: String,
        (read, key): (Ask, String),
    ) -> std::io::Result<()> {
        if self.lock().sent.get(&address) == Some(&Sent::Sending) {
            return Ok(());
        }
        self.lock().sent.insert(address.clone(), Sent::Sending);
        let asks = self.clone();
        std::thread::Builder::new()
            .name("yebisu-core-answer".into())
            .spawn(move || {
                let sent = match type_answer(&backend, &address, &read, &key) {
                    Ok(None) => Sent::Delivered,
                    Ok(Some(now)) => {
                        let slot = (now, Instant::now());
                        asks.lock().asks.insert(address.clone(), slot);
                        Sent::Refused("The question changed; read it again".into())
                    }
                    Err(error) => Sent::Refused(error.to_string()),
                };
                asks.lock().sent.insert(address, sent);
                mark(&inbox);
            })
            .map(drop)
    }
}

pub(super) fn mark(inbox: &Mutex<Live>) {
    if let Ok(mut live) = inbox.lock() {
        live.dirty = true;
    }
}

pub(super) fn attach(
    backend: &CoreBackend,
    address: &str,
    role: Role,
) -> crate::Result<CoreTerminal> {
    // Its own size, so that the program is never made to draw again.
    let terminal = backend.core().get(address)?;
    let size = Size::new(terminal.cols.max(1), terminal.rows.max(1))?;
    Ok(backend.attach(&TerminalId::new(address)?, size, role)?)
}

fn read(terminal: &mut CoreTerminal) -> crate::Result<Option<Ask>> {
    let start = Instant::now();
    while start.elapsed() < PAINT {
        for update in terminal.next(Duration::from_millis(50))? {
            if let SurfaceUpdate::Frame(frame) = update {
                return Ok(Some(parse(&rows(&frame))));
            }
        }
    }
    Ok(None)
}

/// `Ok(None)` when the key was typed; `Ok(Some(ask))` when the terminal asks
/// something else now and nothing was typed.
fn type_answer(
    backend: &CoreBackend,
    address: &str,
    expected: &Ask,
    key: &str,
) -> crate::Result<Option<Ask>> {
    let mut terminal = attach(backend, address, Role::Active)?;
    let now = read(&mut terminal)?.ok_or(crate::Error::CoreState)?;
    if now != *expected {
        return Ok(Some(now));
    }
    let typed = terminal.input_gated(&ClientPaneInputEvent::TextCommit(key.to_owned()))?;
    if let Some(gate) = typed {
        let start = Instant::now();
        while !gate.is_finished() && start.elapsed() < PAINT {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(None)
}

/// The rows of a frame as text; the second half of a wide cell is skipped.
pub(super) fn rows(frame: &FrameData) -> Vec<String> {
    let width = usize::from(frame.width).max(1);
    frame
        .cells
        .chunks(width)
        .map(|row| {
            let text: String = row
                .iter()
                .filter(|cell| !cell.skip)
                .map(|cell| {
                    if cell.symbol.is_empty() {
                        " "
                    } else {
                        &cell.symbol
                    }
                })
                .collect();
            safe_text(&text, COLUMNS).trim_end().to_owned()
        })
        .collect()
}

/// `❯ 1. Yes`, `  2) No`: the number and the words after it.
fn choice(line: &str) -> Option<Choice> {
    let text = line.trim_start_matches(|c: char| c.is_whitespace() || "❯>›│•".contains(c));
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let label = text.get(digits..)?;
    let label = label
        .strip_prefix(". ")
        .or_else(|| label.strip_prefix(") "))?;
    let label = label.trim_end_matches(|c: char| c.is_whitespace() || c == '│');
    (digits == 1 && !label.is_empty()).then(|| Choice {
        key: text[..digits].to_owned(),
        label: label.to_owned(),
    })
}

/// The last block of choices numbered from 1 on the screen, and the lines
/// above it.
pub(crate) fn parse(rows: &[String]) -> Ask {
    let mut start = rows.len();
    let mut choices: Vec<Choice> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let Some(found) = choice(row) else { continue };
        if found.key == "1" {
            choices.clear();
            start = index;
        }
        if found.key == (choices.len() + 1).to_string() && choices.len() < CHOICES {
            choices.push(found);
        }
    }
    if choices.len() < 2 {
        choices.clear();
        start = rows.len();
    }
    let lines: Vec<String> = rows[..start]
        .iter()
        .map(|row| row.trim().to_owned())
        .filter(|row| !row.is_empty())
        .collect();
    let skip = lines.len().saturating_sub(LINES);
    Ask {
        lines: lines[skip..].to_vec(),
        choices,
    }
}

/// Reads the questions of the agents `statuses` reports as blocked, until
/// `stop` is set. The guard-free thread ends with the session: every call it
/// makes fails once the worker has disconnected.
pub(super) fn start(
    backend: CoreBackend,
    asks: Asks,
    statuses: StatusMailbox,
    inbox: Arc<Mutex<Live>>,
    stop: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let look = move || {
        while !stop.load(Ordering::Acquire) {
            let blocked: Vec<String> = statuses
                .latest()
                .unwrap_or_default()
                .into_iter()
                .filter(|s| {
                    s.status
                        .as_ref()
                        .is_some_and(|s| s.state == StatusState::Blocked)
                })
                .map(|s| s.address)
                .collect();
            let next = {
                let mut slots = asks.lock();
                slots.asks.retain(|address, _| blocked.contains(address));
                slots.sent.retain(|address, _| blocked.contains(address));
                let known = |a: &&String| slots.asks.contains_key(a.as_str());
                blocked.iter().find(|a| !known(a)).cloned().or_else(|| {
                    let due = |at: &Instant| at.elapsed() >= REFRESH;
                    let old = slots.asks.iter().filter(|(_, (_, at))| due(at));
                    old.min_by_key(|(_, (_, at))| *at).map(|(a, _)| a.clone())
                })
            };
            let Some(address) = next else {
                std::thread::sleep(LOOK);
                continue;
            };
            let ask = attach(&backend, &address, Role::Observer).and_then(|mut t| read(&mut t));
            let changed = match ask {
                Ok(Some(ask)) => {
                    let slot = (ask.clone(), Instant::now());
                    asks.lock().asks.insert(address, slot).map(|(old, _)| old) != Some(ask)
                }
                // It ended or was answered meanwhile; the next list says so.
                Ok(None) | Err(_) => {
                    std::thread::sleep(LOOK);
                    false
                }
            };
            if changed {
                mark(&inbox);
            }
        }
    };
    std::thread::Builder::new()
        .name("yebisu-core-asks".into())
        .spawn(look)
        .map(drop)
}

impl super::Session {
    /// What the waiting agent at `address` asks, once it was read.
    pub(crate) fn ask(&self, address: &str) -> Option<Ask> {
        self.asks.get(address)
    }
    /// How far the last answer to `address` got.
    pub(crate) fn answered(&self, address: &str) -> Option<Sent> {
        self.asks.sent(address)
    }
    /// Answers the question the user read at `address` with `key`.
    pub(crate) fn answer(&self, address: &str, read: Ask, key: &str) -> crate::Result<()> {
        let backend = self.connection.get().cloned();
        let backend = backend.ok_or(crate::Error::CoreState)?;
        let address = address.to_owned();
        let answer = (read, key.to_owned());
        self.asks
            .answer(backend, self.inbox.clone(), address, answer)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;

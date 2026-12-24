//! The demo herd: two made-up machines with agents and shells, for a person
//! who has no computer to connect yet. It speaks the Herdr 2 protocol
//! ([`wire`]), so the app shows it with the code that shows a real herd.
//!
//! Everything is prepared in here. There is no network, file, process or
//! clock: the caller passes the time, and the same calls at the same times
//! always give the same herd.

mod agent;
mod draft;
mod events;
mod frame;
mod keys;
mod line;
mod record;
mod rpc;
mod script;
mod seed;
mod shell;
mod terminal;
mod view;
pub mod wire;

pub use line::{Line, Span, Tone};
pub use record::{AgentState, Foreground, Record, Status};
pub use terminal::Output;

use crate::{Error, Result};
use events::Events;
use serde_json::Value;
use std::collections::BTreeMap;
use terminal::{Program, Terminal};

/// The demo's host. `.invalid` never resolves, so nothing can dial it.
pub const HOST: &str = "demo@demo.invalid";
/// The demo's name in lists of hosts.
pub const NAME: &str = "Demo herd";
/// The machine the demo core runs on.
pub const MACHINE: &str = "studio";
/// The machine that core added: its terminals are `lab/t1`, `lab/t2`, …
pub const OTHER_MACHINE: &str = "lab";
/// The document that holds the spaces and tabs.
pub const DOCUMENT: &str = "herdr-app";
/// The most live terminals.
pub const MAX_LIVE: usize = 64;

/// Ended terminals that are still listed.
const MAX_ENDED: usize = 32;
/// The largest terminal in cells, on each side.
const MAX_SIDE: u16 = 500;
/// The largest document, as in herdr-core.
const MAX_DOCUMENT: usize = 1 << 20;
const MAX_DOCUMENTS: usize = 32;
const MAX_FILES: usize = 64;
const MAX_LABELS: usize = 32;
/// The most bytes in a name, a label or a folder, and in all of a command.
const MAX_NAME: usize = 255;
const MAX_LABEL: usize = 512;
const MAX_FOLDER: usize = 1_024;
const MAX_COMMAND: usize = 8 << 10;

/// What to start, and where.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// The command; none starts a shell.
    pub argv: Vec<String>,
    /// The folder; none is the home folder.
    pub cwd: Option<String>,
    /// Whether the terminal outlives a lost program.
    pub keep: bool,
    /// Labels, such as the space and the tab it belongs to.
    pub labels: BTreeMap<String, String>,
    /// A name for it.
    pub name: Option<String>,
    /// The machine to start it on; none is the core's own.
    pub on: Option<String>,
}

/// What a terminal shows, for a surface that draws lines itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Every kept line, oldest first, before it wraps.
    pub lines: Vec<Line>,
    /// The line the cursor is in.
    pub row: usize,
    /// The cells left of the cursor in that line.
    pub column: usize,
}

/// The demo's terminals and documents. Connections come and go; it stays.
#[derive(Clone, Debug)]
pub struct DemoHerd {
    documents: BTreeMap<String, (Value, u64)>,
    events: Events,
    /// The next terminal number on the core's machine and on the added one.
    next: (u32, u32),
    now_ms: u64,
    terminals: Vec<Terminal>,
}

impl DemoHerd {
    /// A fresh herd whose clock starts at `now_ms`.
    pub fn new(now_ms: u64) -> Self {
        Self {
            documents: BTreeMap::from([(DOCUMENT.to_owned(), (seed::document(), 1))]),
            events: Events::default(),
            next: (4, 7),
            now_ms,
            terminals: seed::terminals(now_ms),
        }
    }

    /// The latest time the herd was given.
    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// When the herd changes by itself next, if it will.
    pub fn next_due(&self) -> Option<u64> {
        self.terminals.iter().filter_map(Terminal::due).min()
    }

    /// Lets time pass until `now_ms`; true when something changed. A time in
    /// the past changes nothing. Every step runs at its own time, so one long
    /// jump ends the same as many short ones.
    pub fn advance(&mut self, now_ms: u64) -> bool {
        let now_ms = now_ms.max(self.now_ms);
        let mut changed = false;
        loop {
            let due = |(at, terminal): (usize, &Terminal)| Some((terminal.due()?, at));
            let first = self.terminals.iter().enumerate().filter_map(due).min();
            let Some((due, at)) = first.filter(|(due, _)| *due <= now_ms) else {
                break;
            };
            self.now_ms = self.now_ms.max(due);
            self.change(at, |terminal, now| terminal.step(now));
            changed = true;
        }
        self.now_ms = now_ms;
        changed
    }

    /// Every terminal, ended ones too, in the order they started.
    pub fn terminals(&self) -> impl DoubleEndedIterator<Item = &Record> {
        self.terminals.iter().map(|terminal| &terminal.record)
    }

    /// The terminal at `address`.
    pub fn terminal(&self, address: &str) -> Result<&Record> {
        Ok(&self.terminals[self.find(address)?].record)
    }

    fn find(&self, address: &str) -> Result<usize> {
        let mut terminals = self.terminals.iter();
        let found = terminals.position(|terminal| terminal.record.address == address);
        found.ok_or(Error::Missing("terminal"))
    }

    /// The live terminal at `address`.
    fn find_live(&self, address: &str) -> Result<usize> {
        let at = self.find(address)?;
        let live = self.terminals[at].record.live();
        live.then_some(at).ok_or(Error::NotReady("terminal"))
    }

    /// Changes the terminal at index `at`, and tells subscribers what is new.
    fn change(&mut self, at: usize, change: impl FnOnce(&mut Terminal, u64)) {
        let now_ms = self.now_ms;
        let terminal = &mut self.terminals[at];
        let before = terminal.record.clone();
        change(terminal, now_ms);
        let now = &terminal.record;
        self.events.difference(&before, now);
        let state = |record: &Record| record.status.as_ref().map(|status| status.state);
        let finished =
            state(&before) == Some(AgentState::Working) && state(now) == Some(AgentState::Done);
        if finished && let Some(parent) = now.parent.clone() {
            let title = before.title.unwrap_or_default();
            self.tell(&parent, &title);
        }
        self.forget_ended();
    }

    /// Tells the agent at `parent` that its helper finished `title`.
    fn tell(&mut self, parent: &str, title: &str) {
        let now_ms = self.now_ms;
        if let Ok(at) = self.find_live(parent)
            && self.terminals[at].has_agent()
        {
            let text = format!("● Helper finished: {title}");
            self.terminals[at].note(line::line(Tone::Good, text), now_ms);
        }
    }

    /// Drops the oldest ended terminals when there are too many.
    fn forget_ended(&mut self) {
        loop {
            let ended = self.terminals().filter(|record| !record.live());
            if ended.count() <= MAX_ENDED {
                return;
            }
            let oldest = |(at, terminal): (usize, &Terminal)| {
                terminal.record.finished_ms.map(|finished| (finished, at))
            };
            let first = self.terminals.iter().enumerate().filter_map(oldest).min();
            let Some((_, at)) = first else { return };
            let gone = self.terminals.remove(at).record;
            let nothing = Value::Object(serde_json::Map::new());
            self.events.terminal(&gone.address, "removed", nothing);
        }
    }

    /// Starts a terminal and returns its address.
    pub fn run(&mut self, start: Start) -> Result<String> {
        let other = match start.on.as_deref() {
            None | Some(MACHINE) => false,
            Some(OTHER_MACHINE) => true,
            Some(_) => return Err(Error::Missing("machine")),
        };
        if self.terminals().filter(|record| record.live()).count() >= MAX_LIVE {
            return Err(Error::Full("the demo herd"));
        }
        let command = start.argv.iter().map(String::len).sum::<usize>() + start.argv.len();
        bounded("command", command, MAX_COMMAND)?;
        let cwd = start.cwd.as_deref().filter(|cwd| !cwd.is_empty());
        let cwd = cwd.unwrap_or("/home/demo");
        plain("folder", cwd, MAX_FOLDER)?;
        if let Some(name) = &start.name {
            plain("name", name, MAX_NAME)?;
        }
        let labels = labelled(BTreeMap::new(), &start.labels)?;
        let (number, machine) = if other {
            (&mut self.next.1, OTHER_MACHINE)
        } else {
            (&mut self.next.0, MACHINE)
        };
        let own = format!("t{number}");
        *number = number.saturating_add(1);
        let address = if other {
            format!("{machine}/{own}")
        } else {
            own
        };
        let pid = 5_000_i32.saturating_add_unsigned(self.next.0.saturating_add(self.next.1));
        let mut record = seed::record(address.clone(), cwd, pid, self.now_ms);
        let app = start.argv.first().and_then(|command| agent::app(command));
        let program = match app {
            Some(app) => Program::Agent(Box::new(agent::Agent::idle(app, 0))),
            None => Program::Shell(shell::Shell::new(machine, cwd)),
        };
        let greeting = match app {
            Some(_) => "This agent is made up. Write something to it.",
            None => "This is the demo herd. Type help to see what it knows.",
        };
        record.argv = start.argv;
        record.keep = start.keep;
        record.labels = labels;
        record.name = start.name;
        let printed = vec![line::line(Tone::Dim, greeting)];
        let terminal = Terminal::new(record, program, printed);
        let created = terminal.record.to_json();
        self.events.terminal(&address, "created", created);
        self.terminals.push(terminal);
        Ok(address)
    }

    /// Ends the terminal at `address` and the helpers its agent started, but
    /// not a helper that a space shows: a person closes that pane.
    pub fn kill(&mut self, address: &str) -> Result<()> {
        self.find_live(address)?;
        let mut ending = vec![address.to_owned()];
        while let Some(address) = ending.pop() {
            let helpers = self.terminals().filter(|record| record.live());
            let helpers = helpers.filter(|record| {
                let shown = record.labels.contains_key("herdr.space");
                !shown && record.parent.as_deref() == Some(&address)
            });
            ending.extend(helpers.map(|record| record.address.clone()));
            if let Ok(at) = self.find_live(&address) {
                self.change(at, |terminal, now| terminal.end("killed", None, now));
            }
        }
        Ok(())
    }

    /// A person typed `bytes` in the terminal at `address`.
    pub fn input(&mut self, address: &str, bytes: &[u8]) -> Result<()> {
        let at = self.find_live(address)?;
        self.change(at, |terminal, now| terminal.input(bytes, now));
        Ok(())
    }

    /// Sets the size of the terminal at `address`, within what the demo draws.
    pub fn resize(&mut self, address: &str, cols: u16, rows: u16) -> Result<()> {
        let at = self.find_live(address)?;
        let (cols, rows) = (cols.clamp(1, MAX_SIDE), rows.clamp(1, MAX_SIDE));
        self.change(at, |terminal, _| terminal.resize(cols, rows));
        Ok(())
    }

    /// Writes labels over the ones of the terminal at `address`; an empty
    /// value removes its label.
    pub fn label(&mut self, address: &str, labels: &BTreeMap<String, String>) -> Result<()> {
        let at = self.find_live(address)?;
        let labels = labelled(self.terminals[at].record.labels.clone(), labels)?;
        self.change(at, |terminal, _| terminal.record.labels = labels);
        Ok(())
    }

    /// Takes a file of `bytes` bytes for the terminal at `address`, and
    /// returns the path to paste, one no other file has. Only the path is
    /// kept, and it is one word for a shell.
    pub fn put(&mut self, address: &str, name: &str, bytes: usize) -> Result<String> {
        let at = self.find_live(address)?;
        plain("name", name, MAX_NAME)?;
        if matches!(name, "" | "." | "..") || name.contains(['/', '\\']) {
            return Err(Error::Invalid("name"));
        }
        bounded("file", bytes, frame::MAX_PAYLOAD)?;
        let files = &mut self.terminals[at].files;
        if files.len() >= MAX_FILES {
            return Err(Error::Full("the terminal's files"));
        }
        let word = |c: char| !c.is_ascii() || c.is_ascii_alphanumeric() || "._-+,@%".contains(c);
        let name = name.replace(|c| !word(c), "_");
        let (stem, end) = match name.rfind('.') {
            Some(dot) if dot > 0 => name.split_at(dot),
            _ => (name.as_str(), ""),
        };
        let folder = address.replace('/', "-");
        let folder = format!("/home/demo/.local/state/herdr-core/put/{folder}");
        let mut path = format!("{folder}/{name}");
        let mut number = 1;
        while files.contains(&path) {
            number += 1;
            path = format!("{folder}/{stem}-{number}{end}");
        }
        files.push(path.clone());
        Ok(path)
    }

    /// What the terminal at `address` shows, as lines.
    pub fn screen(&self, address: &str) -> Result<Screen> {
        let (lines, row, before) = self.terminals[self.find(address)?].screen();
        let column = before.iter().map(|span| line::cells(&span.text)).sum();
        Ok(Screen { lines, row, column })
    }

    /// Bytes for a viewer of the terminal at `address` that has seen up to
    /// `seen`: what is new, or the whole screen with `history` lines above it
    /// for a new viewer and for one that is too far behind.
    pub fn output(&self, address: &str, seen: Option<u64>, history: u32) -> Result<Output> {
        Ok(self.terminals[self.find(address)?].output(seen, history))
    }

    /// Document `name` and its version; null and zero when it was never
    /// written.
    pub fn document(&self, name: &str) -> (&Value, u64) {
        let found = self.documents.get(name);
        found.map_or((&Value::Null, 0), |(value, version)| (value, *version))
    }

    /// Writes document `name` over `version`, the one that was read, and
    /// returns the new version.
    pub fn set_document(&mut self, name: &str, value: Value, version: u64) -> Result<u64> {
        plain("name", name, MAX_NAME)?;
        if name.is_empty() {
            return Err(Error::Invalid("name"));
        }
        bounded("document", value.to_string().len(), MAX_DOCUMENT)?;
        let known = self.documents.contains_key(name);
        if !known && self.documents.len() >= MAX_DOCUMENTS {
            return Err(Error::Full("the demo herd"));
        }
        if version != self.document(name).1 {
            return Err(Error::Conflict("document"));
        }
        let version = version.saturating_add(1);
        self.documents.insert(name.to_owned(), (value, version));
        self.events.document(name, version);
        Ok(version)
    }

    /// The number of the newest change.
    pub fn seq(&self) -> u64 {
        self.events.seq()
    }

    /// The changes after `seen`, one JSON line each; none when some are gone
    /// and every terminal has to be read again.
    pub fn events(&self, seen: u64) -> Option<impl Iterator<Item = &str>> {
        self.events.after(seen)
    }
}

/// Refuses `size` over `limit`.
fn bounded(what: &'static str, size: usize, limit: usize) -> Result<()> {
    let fits = size <= limit;
    fits.then_some(()).ok_or(Error::TooLarge { what, limit })
}

/// Refuses text over `limit` bytes or with control characters.
fn plain(what: &'static str, text: &str, limit: usize) -> Result<()> {
    bounded(what, text.len(), limit)?;
    let control = text.chars().any(char::is_control);
    (!control).then_some(()).ok_or(Error::Invalid(what))
}

/// `labels` with `changes` written over them.
fn labelled(
    mut labels: BTreeMap<String, String>,
    changes: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    bounded("labels", changes.len(), MAX_LABELS)?;
    for (name, value) in changes {
        plain("label", name, MAX_NAME)?;
        plain("label", value, MAX_LABEL)?;
        if name.is_empty() {
            return Err(Error::Invalid("label"));
        }
        if value.is_empty() {
            labels.remove(name);
        } else {
            labels.insert(name.clone(), value.clone());
        }
    }
    bounded("labels", labels.len(), MAX_LABELS)?;
    Ok(labels)
}

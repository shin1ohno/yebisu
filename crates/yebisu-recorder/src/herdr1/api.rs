//! Every question the recorder asks a Herdr 1 server, and nothing else.
//!
//! [`Question`] is the whole list: all of them only read. Two rules keep it
//! that way. `pane.read` is only ever asked for ANSI text and at most the
//! rows of the screen, because the same method with plain text and more rows
//! types mouse wheel input into an idle agent; `agent.read` does the same and
//! is not here at all.

use super::{
    error::{Error, Result},
    row::{self, Row},
    wire,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    cell::Cell,
    collections::BTreeMap,
    marker::PhantomData,
    os::unix::net::UnixStream,
    path::PathBuf,
    time::{Duration, Instant},
};

/// Answers that list panes or agents, or show one screen.
const MAX_ANSWER: usize = 8 << 20;
/// The history of one pane as text.
const MAX_TEXT: usize = 48 << 20;
/// Rows of history read in one piece; Herdr keeps about 9,300 by default.
const MAX_ROWS: u64 = 40_000;
/// Panes or agents of one session that are looked at.
const MAX_LISTED: usize = 2048;
/// A healthy server answers in a millisecond.
const PATIENCE: Duration = Duration::from_secs(4);
/// What an answer takes at most when nothing else runs on the host: about 0.2
/// ms, and 30 ms for a megabyte of history (measured with 0.9.5).
const SLOW_QUESTION: Duration = Duration::from_micros(500);
const SLOW_BYTE: Duration = Duration::from_nanos(50);

/// What an answer of so many bytes may cost the server.
pub fn work(bytes: u64) -> Duration {
    SLOW_QUESTION + SLOW_BYTE * u32::try_from(bytes).unwrap_or(u32::MAX)
}

#[derive(Debug, Serialize)]
#[serde(tag = "method", content = "params")]
pub(super) enum Question<'a> {
    #[serde(rename = "ping")]
    Ping {},
    #[serde(rename = "pane.list")]
    Panes {},
    #[serde(rename = "agent.list")]
    Agents {},
    #[serde(rename = "workspace.list")]
    Workspaces {},
    #[serde(rename = "pane.get")]
    Pane { pane_id: &'a str },
    #[serde(rename = "pane.process_info")]
    Program { pane_id: &'a str },
    #[serde(rename = "pane.copy_motion")]
    Revision {
        pane_id: &'a str,
        cursor: Point,
        motion: Motion,
    },
    #[serde(rename = "pane.selection.read")]
    Text {
        pane_id: &'a str,
        anchor: Point,
        cursor: Point,
    },
    #[serde(rename = "pane.read")]
    Screen {
        pane_id: &'a str,
        source: Source,
        format: Format,
        lines: u16,
    },
    #[serde(rename = "events.subscribe")]
    Follow { subscriptions: [Follow; 2] },
}

/// Events that say what the lists may miss: panes that live for a moment.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(tag = "type")]
pub(super) enum Follow {
    #[serde(rename = "workspace.created")]
    Workspaces {},
    #[serde(rename = "pane.created")]
    Panes {},
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(super) struct Point {
    row: u64,
    col: u16,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Motion {
    LineEnd,
}

/// What `pane.read` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The rows in the pane's window, wherever the owner scrolled it.
    Visible,
    /// The last rows with content, wherever the owner scrolled.
    Recent,
}

/// Plain text is not here: asking for it can type into the pane.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Format {
    Ansi,
}

#[derive(Serialize)]
struct Envelope<'a> {
    id: &'static str,
    #[serde(flatten)]
    question: Question<'a>,
}

#[derive(Deserialize)]
struct Answer<T> {
    result: Option<T>,
    error: Option<Fault>,
}

#[derive(Deserialize)]
struct Fault {
    #[serde(default)]
    code: String,
}

/// How far a pane is scrolled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Scroll {
    pub offset_from_bottom: u64,
    pub max_offset_from_bottom: u64,
    pub viewport_rows: u64,
}

/// The rows of a pane: `above` the screen, and on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub above: u64,
    pub rows: u16,
    /// The owner looks at older rows, so `Visible` is not the screen.
    pub scrolled: bool,
}

impl View {
    pub fn end(self) -> u64 {
        self.above + u64::from(self.rows)
    }
}

impl TryFrom<Scroll> for View {
    type Error = Error;
    fn try_from(scroll: Scroll) -> Result<Self> {
        let rows = u16::try_from(scroll.viewport_rows)
            .ok()
            .filter(|rows| (1..=1000).contains(rows))
            .ok_or(Error::Strange("pane.get"))?;
        if scroll.max_offset_from_bottom > u64::from(u32::MAX) {
            return Err(Error::Strange("pane.get"));
        }
        Ok(Self {
            above: scroll.max_offset_from_bottom,
            rows,
            scrolled: scroll.offset_from_bottom != 0,
        })
    }
}

/// An agent's own session: a lead to its record on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AgentSession {
    pub source: String,
    pub agent: String,
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PaneInfo {
    pub pane_id: String,
    pub terminal_id: String,
    pub workspace_id: String,
    pub tab_id: String,
    pub cwd: Option<String>,
    pub label: Option<String>,
    pub agent: Option<String>,
    pub title: Option<String>,
    pub terminal_title_stripped: Option<String>,
    pub agent_session: Option<AgentSession>,
    pub scroll: Option<Scroll>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AgentInfo {
    pub terminal_id: String,
    pub agent: Option<String>,
    pub display_agent: Option<String>,
    pub title: Option<String>,
    pub agent_status: String,
    pub state_labels: BTreeMap<String, String>,
    pub state_change_seq: u64,
    pub completion_seq: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub argv: Option<Vec<String>>,
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Program {
    pub shell_pid: Option<u32>,
    pub foreground_process_group_id: Option<u32>,
    pub foreground_processes: Vec<Process>,
}

#[derive(Debug, Deserialize)]
struct Pong {
    version: String,
}

#[derive(Debug, Deserialize)]
pub struct Panes {
    panes: Vec<PaneInfo>,
}

#[derive(Debug, Deserialize)]
pub struct Agents {
    agents: Vec<AgentInfo>,
}

#[derive(Debug, Deserialize)]
struct Workspaces {
    workspaces: Vec<Workspace>,
}

#[derive(Debug, Deserialize)]
pub struct Workspace {
    pub workspace_id: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Deserialize)]
struct Got {
    pane: PaneInfo,
}

#[derive(Debug, Deserialize)]
struct Processes {
    process_info: Program,
}

#[derive(Debug, Deserialize)]
pub struct Revision {
    content_revision: u64,
}

#[derive(Debug, Deserialize)]
pub struct Selected {
    text: String,
}

#[derive(Debug, Deserialize)]
pub struct Screen {
    read: ScreenText,
}

#[derive(Debug, Deserialize)]
struct ScreenText {
    text: String,
}

/// One server and what asking it has cost.
#[derive(Debug)]
pub struct Api {
    socket: PathBuf,
    /// How long an answer is waited for.
    patience: Cell<Duration>,
    asked: Cell<u64>,
    /// Work the server did for the answers, as far as waiting shows it.
    work: Cell<Duration>,
    /// Questions on their way, and since when there are any.
    open: Cell<usize>,
    since: Cell<Instant>,
    /// Questions and bytes of answers since then.
    batch: Cell<(u32, usize)>,
}

/// An answer on its way.
#[derive(Debug)]
#[must_use]
pub struct Reply<T> {
    asked: wire::Asked,
    what: &'static str,
    limit: usize,
    is: PhantomData<T>,
}

impl Api {
    pub fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            patience: Cell::new(PATIENCE),
            asked: Cell::new(0),
            work: Cell::new(Duration::ZERO),
            open: Cell::new(0),
            since: Cell::new(Instant::now()),
            batch: Cell::new((0, 0)),
        }
    }

    /// Questions asked, and about how long the server worked on them.
    pub fn cost(&self) -> (u64, Duration) {
        (self.asked.get(), self.work.get())
    }

    /// Waits no longer than this for an answer from now on.
    pub fn hurry(&self, patience: Duration) {
        self.patience.set(patience);
    }

    /// Forgets the questions a failed round left open.
    pub fn settle(&self) {
        self.open.set(0);
    }

    fn ask<T>(&self, what: &'static str, question: Question<'_>, limit: usize) -> Result<Reply<T>> {
        let started = Instant::now();
        let asked = self.send(what, question)?;
        if self.open.get() == 0 {
            self.since.set(started);
            self.batch.set((0, 0));
        }
        self.open.set(self.open.get() + 1);
        self.batch.set((self.batch.get().0 + 1, self.batch.get().1));
        Ok(Reply {
            asked,
            what,
            limit,
            is: PhantomData,
        })
    }

    fn send(&self, what: &'static str, question: Question<'_>) -> Result<wire::Asked> {
        let envelope = Envelope {
            id: "yebisu-recorder",
            question,
        };
        let mut line = serde_json::to_vec(&envelope).map_err(|_| Error::Strange(what))?;
        line.push(b'\n');
        self.asked.set(self.asked.get() + 1);
        wire::ask(&self.socket, &line, self.patience.get())
    }

    /// A connection on which the server says when a pane or a workspace is
    /// made, one line each. Nothing else is ever asked on it.
    pub fn follow(&self) -> Result<UnixStream> {
        let subscriptions = [Follow::Workspaces {}, Follow::Panes {}];
        let asked = self.send("events.subscribe", Question::Follow { subscriptions })?;
        Ok(asked.into_stream())
    }

    /// Waits for an answer.
    pub fn answer<T: DeserializeOwned>(&self, reply: Reply<T>) -> Result<T> {
        let Reply {
            asked, what, limit, ..
        } = reply;
        let answer = asked.answer(limit);
        self.answered(answer.as_ref().map_or(0, Vec::len));
        let answer: Answer<T> =
            serde_json::from_slice(&answer?).map_err(|_| Error::Strange(what))?;
        if let Some(result) = answer.result {
            return Ok(result);
        }
        Err(match answer.error.map(|fault| fault.code).as_deref() {
            Some("pane_not_found") => Error::Gone,
            Some("selection_unavailable" | "copy_motion_unavailable") => Error::OutOfRange,
            Some(_) => Error::Refused(what),
            None => Error::Strange(what),
        })
    }

    /// Counts the wait once all answers are there. On a busy host most of it
    /// is waiting for a processor, not work, so a question counts for no more
    /// than a slow answer of its length takes.
    fn answered(&self, bytes: usize) {
        let (questions, before) = self.batch.get();
        let bytes = before + bytes;
        self.batch.set((questions, bytes));
        self.open.set(self.open.get().saturating_sub(1));
        if self.open.get() == 0 {
            let most =
                SLOW_QUESTION * questions + SLOW_BYTE * u32::try_from(bytes).unwrap_or(u32::MAX);
            let waited = self.since.get().elapsed().min(most);
            self.work.set(self.work.get() + waited);
        }
    }

    /// The server's version, as it spells it.
    pub fn version(&self) -> Result<String> {
        let pong: Pong = self.answer(self.ask("ping", Question::Ping {}, MAX_ANSWER)?)?;
        Ok(pong.version)
    }

    pub fn ask_panes(&self) -> Result<Reply<Panes>> {
        self.ask("pane.list", Question::Panes {}, MAX_ANSWER)
    }

    pub fn ask_agents(&self) -> Result<Reply<Agents>> {
        self.ask("agent.list", Question::Agents {}, MAX_ANSWER)
    }

    pub fn panes(&self, reply: Reply<Panes>) -> Result<Vec<PaneInfo>> {
        let mut panes = self.answer(reply)?.panes;
        panes.truncate(MAX_LISTED);
        Ok(panes)
    }

    pub fn agents(&self, reply: Reply<Agents>) -> Result<Vec<AgentInfo>> {
        let mut agents = self.answer(reply)?.agents;
        agents.truncate(MAX_LISTED);
        Ok(agents)
    }

    /// Workspaces by id, with the names the owner gave them.
    pub fn workspaces(&self) -> Result<BTreeMap<String, String>> {
        let reply: Reply<Workspaces> =
            self.ask("workspace.list", Question::Workspaces {}, MAX_ANSWER)?;
        let workspaces = self.answer(reply)?.workspaces.into_iter();
        Ok(workspaces
            .take(MAX_LISTED)
            .map(|workspace| (workspace.workspace_id, workspace.label))
            .collect())
    }

    pub fn view(&self, pane_id: &str) -> Result<View> {
        let reply: Reply<Got> = self.ask("pane.get", Question::Pane { pane_id }, MAX_ANSWER)?;
        let scroll = self.answer(reply)?.pane.scroll;
        scroll.ok_or(Error::Strange("pane.get"))?.try_into()
    }

    pub fn program(&self, pane_id: &str) -> Result<Program> {
        let question = Question::Program { pane_id };
        let reply: Reply<Processes> = self.ask("pane.process_info", question, MAX_ANSWER)?;
        Ok(self.answer(reply)?.process_info)
    }

    /// Two steps for every read of the program's output, at most 8 KiB each;
    /// odd while one is being drawn. `row` is any row the pane has.
    pub fn ask_revision(&self, pane_id: &str, row: u64) -> Result<Reply<Revision>> {
        let question = Question::Revision {
            pane_id,
            cursor: Point { row, col: 0 },
            motion: Motion::LineEnd,
        };
        self.ask("pane.copy_motion", question, MAX_ANSWER)
    }

    pub fn revision(&self, reply: Reply<Revision>) -> Result<u64> {
        Ok(self.answer(reply)?.content_revision)
    }

    /// Rows `from..to` as text: soft wraps joined, one line per line break.
    /// The last row is read up to column `cols - 1`, which has to exist.
    pub fn ask_text(
        &self,
        pane_id: &str,
        from: u64,
        to: u64,
        cols: u16,
    ) -> Result<Reply<Selected>> {
        let anchor = Point { row: from, col: 0 };
        let cursor = Point {
            row: to.saturating_sub(1).max(from),
            col: cols.saturating_sub(1),
        };
        self.selection(pane_id, anchor, cursor)
    }

    pub fn text(&self, reply: Reply<Selected>) -> Result<String> {
        Ok(self.answer(reply)?.text)
    }

    /// Whether `row` has a column `col`.
    pub fn has_column(&self, pane_id: &str, row: u64, col: u16) -> Result<bool> {
        let point = Point { row, col };
        match self.answer(self.selection(pane_id, point, point)?) {
            Ok(_) => Ok(true),
            Err(Error::OutOfRange) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn selection(&self, pane_id: &str, anchor: Point, cursor: Point) -> Result<Reply<Selected>> {
        let question = Question::Text {
            pane_id,
            anchor,
            cursor,
        };
        self.ask("pane.selection.read", question, MAX_TEXT)
    }

    /// The first row to ask for so that rows `..to` fit in one answer.
    pub fn reach(to: u64, cols: u16) -> u64 {
        let row = 4 * u64::from(cols) + 2;
        to.saturating_sub(MAX_ROWS.min(MAX_TEXT as u64 / row))
    }

    /// At most `rows` rows with their colours. `rows` is the height of the
    /// screen and never more.
    pub fn ask_screen(&self, pane_id: &str, source: Source, rows: u16) -> Result<Reply<Screen>> {
        let question = Question::Screen {
            pane_id,
            source,
            format: Format::Ansi,
            lines: rows,
        };
        self.ask("pane.read", question, MAX_ANSWER)
    }

    pub fn screen(&self, reply: Reply<Screen>, rows: u16) -> Result<Vec<Row>> {
        let text = self.answer(reply)?.read.text;
        Ok(row::parse(&text, usize::from(rows)))
    }
}

#[cfg(test)]
#[path = "api_tests.rs"]
mod tests;

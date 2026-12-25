//! One demo terminal: its record, its program, the lines it printed, and the
//! bytes its viewers follow.
use super::{
    agent::Agent,
    keys::Keys,
    line::{Line, Tone, line},
    record::{Foreground, Record},
    shell::Shell,
    view::{Log, Region},
};
use std::collections::VecDeque;

/// Lines and text kept to scroll back in. A whole paint has to fit in the
/// 256 KiB a viewer takes at once.
const MAX_LINES: usize = 500;
const MAX_TEXT: usize = 96 << 10;

/// What runs in a terminal.
#[derive(Clone, Debug)]
pub(super) enum Program {
    Agent(Box<Agent>),
    Shell(Shell),
    /// Nothing: the program ended.
    Ended,
}

/// What a program did with a key or a step.
#[derive(Debug, Default)]
pub(super) struct Reply {
    pub(super) lines: VecDeque<Line>,
    pub(super) clear: bool,
    pub(super) next: Next,
}

/// What runs after this.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum Next {
    #[default]
    Same,
    /// The program of the terminal ended.
    Exit,
    /// An agent started in the shell.
    Agent(&'static str),
    /// The agent ended, and its shell is back.
    Shell,
}

impl Reply {
    /// Prints one line.
    pub(super) fn say(&mut self, line: Line) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// Prints several lines.
    pub(super) fn say_all(&mut self, lines: impl IntoIterator<Item = Line>) {
        lines.into_iter().for_each(|line| self.say(line));
    }

    /// Takes everything off the screen, also what was just printed.
    pub(super) fn wipe(&mut self) {
        self.lines.clear();
        self.clear = true;
    }
}

/// What a viewer gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Whether the bytes draw the whole screen, not only what is new.
    pub repaint: bool,
    /// Bytes for a terminal.
    pub bytes: Vec<u8>,
    /// The position to ask from next time.
    pub seen: u64,
}

#[derive(Clone, Debug)]
pub(super) struct Terminal {
    pub(super) record: Record,
    program: Program,
    lines: VecDeque<Line>,
    text: usize,
    region: Region,
    log: Log,
    keys: Keys,
    /// The paths of files a person sent here.
    pub(super) files: Vec<String>,
}

fn size(line: &Line) -> usize {
    line.iter().map(|span| span.text.len() + 16).sum()
}

impl Terminal {
    pub(super) fn new(record: Record, program: Program, printed: Vec<Line>) -> Self {
        let mut terminal = Self {
            record,
            program,
            lines: VecDeque::new(),
            text: 0,
            region: Region::default(),
            log: Log::default(),
            keys: Keys::default(),
            files: Vec::new(),
        };
        let mut reply = Reply::default();
        reply.say_all(printed);
        terminal.settle(reply, terminal.record.created_ms);
        terminal
    }

    /// When the program does something by itself next.
    pub(super) fn due(&self) -> Option<u64> {
        match &self.program {
            Program::Agent(agent) => agent.due(),
            Program::Shell(_) | Program::Ended => None,
        }
    }

    /// The program does what is due at `now_ms`.
    pub(super) fn step(&mut self, now_ms: u64) {
        let mut reply = Reply::default();
        if let Program::Agent(agent) = &mut self.program {
            agent.step(&mut reply);
        }
        self.settle(reply, now_ms);
    }

    /// A person typed `bytes`.
    pub(super) fn input(&mut self, bytes: &[u8], now_ms: u64) {
        let mut reply = Reply::default();
        for key in self.keys.feed(bytes) {
            match &mut self.program {
                Program::Agent(agent) => agent.key(key, &self.files, now_ms, &mut reply),
                Program::Shell(shell) => shell.key(key, &mut reply),
                Program::Ended => return,
            }
            if reply.next != Next::Same {
                self.settle(std::mem::take(&mut reply), now_ms);
            }
        }
        self.settle(reply, now_ms);
    }

    /// Prints a line an agent did not ask for.
    pub(super) fn note(&mut self, line: Line, now_ms: u64) {
        let mut reply = Reply::default();
        reply.say(line);
        self.settle(reply, now_ms);
    }

    /// Whether an agent runs here.
    pub(super) fn has_agent(&self) -> bool {
        matches!(self.program, Program::Agent(_))
    }

    /// Sets the size, which draws everything again.
    pub(super) fn resize(&mut self, cols: u16, rows: u16) {
        if (self.record.cols, self.record.rows) != (cols, rows) {
            (self.record.cols, self.record.rows) = (cols, rows);
            self.region = self.draw();
            self.log.restart();
        }
    }

    /// The program ends for `reason`.
    pub(super) fn end(&mut self, reason: &str, exit_code: Option<i32>, now_ms: u64) {
        self.program = Program::Ended;
        self.record.reason = Some(reason.to_owned());
        self.record.exit_code = exit_code;
        self.record.finished_ms = Some(now_ms);
        self.record.foreground = None;
        self.record.status = None;
        self.settle(Reply::default(), now_ms);
    }

    /// The region as the program wants it now.
    fn draw(&self) -> Region {
        let cols = self.record.cols;
        let region = match &self.program {
            Program::Agent(agent) => agent.region(cols),
            Program::Shell(shell) => shell.region(cols),
            Program::Ended => {
                let mut region = Region::default();
                region.point(line(Tone::Dim, "[ended]"));
                region
            }
        };
        region.fit(cols, self.record.rows)
    }

    /// Takes in what the program did: the record, the lines and the screen.
    fn settle(&mut self, reply: Reply, now_ms: u64) {
        match reply.next {
            Next::Same => {}
            Next::Exit => {
                self.print(&reply);
                self.end("exited", Some(0), now_ms);
                return;
            }
            Next::Agent(app) => {
                let agent = Agent::idle(app, self.record.turn);
                self.program = Program::Agent(Box::new(agent));
            }
            Next::Shell => {
                let shell = Shell::new(self.record.machine(), &self.record.cwd);
                self.program = Program::Shell(shell);
            }
        }
        self.report(now_ms);
        self.print(&reply);
    }

    fn print(&mut self, reply: &Reply) {
        if reply.clear {
            self.lines.clear();
            self.text = 0;
        }
        for line in &reply.lines {
            self.text += size(line);
            self.lines.push_back(line.clone());
        }
        while self.lines.len() > MAX_LINES || self.text > MAX_TEXT {
            let Some(line) = self.lines.pop_front() else {
                break;
            };
            self.text -= size(&line);
        }
        let region = self.draw();
        if reply.clear {
            self.log.restart();
        } else if !reply.lines.is_empty() || region != self.region {
            self.log.push(&self.region.update(&reply.lines, &region));
        }
        self.region = region;
    }

    /// Copies what the program says about itself into the record.
    fn report(&mut self, now_ms: u64) {
        let record = &mut self.record;
        let (argv, status) = match &self.program {
            Program::Agent(agent) => {
                record.turn = agent.turn;
                let status = agent.status();
                record.title = Some(status.title.clone()).filter(|title| !title.is_empty());
                (status.app.clone(), Some(status))
            }
            Program::Shell(shell) => {
                record.title = None;
                (shell.name().to_owned(), None)
            }
            Program::Ended => return,
        };
        let state = |status: &Option<_>| status.as_ref().map(|s: &super::Status| s.state);
        if state(&record.status) != state(&status) {
            record.status_ms = now_ms;
        }
        record.status = status;
        record.foreground = Some(Foreground {
            argv: vec![argv],
            pid: record.pid,
        });
    }

    /// The printed lines and the region, with the cursor's row in them.
    pub(super) fn screen(&self) -> (Vec<Line>, usize, &Line) {
        let lines = self.lines.iter().chain(&self.region.lines);
        let row = self.lines.len() + self.region.row;
        (lines.cloned().collect(), row, &self.region.before)
    }

    /// What a viewer that has seen up to `seen` needs, with `history` lines
    /// above the screen when it needs everything.
    pub(super) fn output(&self, seen: Option<u64>, history: u32) -> Output {
        let news = seen.and_then(|seen| self.log.since(seen));
        let repaint = news.is_none();
        let bytes = news.unwrap_or_else(|| {
            let history = usize::try_from(history).unwrap_or(usize::MAX);
            let wanted = history.saturating_add(self.record.rows.into());
            let above = self.lines.len().saturating_sub(wanted);
            self.region.paint(self.lines.iter().skip(above))
        });
        Output {
            repaint,
            bytes,
            seen: self.log.end(),
        }
    }
}

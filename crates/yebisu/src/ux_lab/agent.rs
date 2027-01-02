//! One simulated agent: it works, asks, finishes and fails on its plan, acts
//! on the keys that reach it, and draws what its program would draw. No clock,
//! thread or wire here: `host.rs` drives it with the simulated time.
use super::{
    face::{Block, Face, transcript},
    fleet::{AgentSpec, Happened, Phase, Question, Step},
};
use std::collections::VecDeque;

/// Lines kept per terminal.
const HISTORY: usize = 600;
/// The size of a terminal nobody has looked at yet.
const SIZE: (u16, u16) = (120, 36);

/// What happened, with the second it happened at.
pub(crate) type News = Vec<(f64, Happened)>;

/// One key press as the program reads it.
#[derive(Clone, Debug, PartialEq)]
enum Key {
    Text(String),
    Paste(String),
    Enter,
    Escape,
    Up,
    Down,
    Backspace,
    Interrupt,
    Other,
}

/// Turns the bytes of a terminal into keys. A sequence or a character that
/// is cut by the end of a frame waits for the next one.
#[derive(Debug, Default)]
struct Reader {
    bytes: Vec<u8>,
    pasting: Option<String>,
}

impl Reader {
    fn read(&mut self, bytes: &[u8]) -> Vec<Key> {
        self.bytes.extend_from_slice(bytes);
        let (text, cut) = match std::str::from_utf8(&self.bytes) {
            Ok(text) => (text.to_owned(), Vec::new()),
            Err(e) if e.error_len().is_none() => {
                let (whole, cut) = self.bytes.split_at(e.valid_up_to());
                (String::from_utf8_lossy(whole).into_owned(), cut.to_vec())
            }
            Err(_) => (
                String::from_utf8_lossy(&self.bytes).into_owned(),
                Vec::new(),
            ),
        };
        self.bytes = cut;
        let mut keys = Vec::new();
        let mut rest = text.as_str();
        while let Some(c) = rest.chars().next() {
            if let Some(tail) = rest.strip_prefix("\x1b[") {
                let Some(end) = tail.find(|c: char| ('\x40'..='\x7e').contains(&c)) else {
                    self.bytes.splice(0..0, rest.bytes());
                    break;
                };
                let (sequence, after) = tail.split_at(end + 1);
                rest = after;
                match sequence {
                    "200~" => self.pasting = Some(String::new()),
                    "201~" => keys.extend(self.pasting.take().map(Key::Paste)),
                    "A" => keys.push(Key::Up),
                    "B" => keys.push(Key::Down),
                    "27u" => keys.push(Key::Escape),
                    // Focus reports are not keys.
                    "I" | "O" => {}
                    _ => keys.push(Key::Other),
                }
                continue;
            }
            rest = &rest[c.len_utf8()..];
            if let Some(pasted) = &mut self.pasting {
                pasted.push(if c == '\r' { '\n' } else { c });
                continue;
            }
            let key = match c {
                '\x1b' => Key::Escape,
                '\r' | '\n' => Key::Enter,
                '\x7f' | '\x08' => Key::Backspace,
                '\x03' => Key::Interrupt,
                c if c.is_control() => Key::Other,
                c => match keys.last_mut() {
                    Some(Key::Text(text)) => {
                        text.push(c);
                        continue;
                    }
                    _ => Key::Text(c.into()),
                },
            };
            keys.push(key);
        }
        keys
    }
}

/// Everything a block depends on, besides what never changes.
#[derive(Debug, PartialEq)]
struct Parts {
    step: usize,
    entered: f64,
    seconds: u64,
    picked: usize,
    typed: String,
    cols: u16,
}

pub(crate) struct Agent {
    pub(crate) spec: AgentSpec,
    folder: String,
    step: usize,
    entered: f64,
    now: f64,
    printed: usize,
    transcript: VecDeque<String>,
    typed: String,
    pictures: usize,
    picked: usize,
    reader: Reader,
    size: (u16, u16),
    /// Somebody's screen shows it: output is worth making.
    watched: bool,
    /// Lines not yet sent to the viewers.
    fresh: Vec<String>,
    /// What the viewers' screens end with.
    drawn: Option<Block>,
    /// What it was made of: hosts ask a hundred times a second.
    made_of: Option<Parts>,
    output: String,
}

/// `~/src/api` of `/home/owner/src/api`.
fn short(folder: &str) -> String {
    match folder.strip_prefix("/home/owner") {
        Some(rest) => format!("~{rest}"),
        None => folder.to_owned(),
    }
}

/// Whether the owner's `text` says what was meant: case, spaces and a final
/// mark do not count, nor does a slip in a longer text.
pub(crate) fn says(text: &str, meant: &str) -> bool {
    let clean = |text: &str| -> Vec<char> {
        let text = text.trim().trim_end_matches(['.', '。', '!', '！']);
        let kept = text.chars().filter(|c| !c.is_whitespace());
        kept.flat_map(char::to_lowercase).collect()
    };
    let (text, meant) = (clean(text), clean(meant));
    if meant == ['y'] || meant == ['n'] {
        let whole: &[char] = if meant == ['y'] {
            &['y', 'e', 's']
        } else {
            &['n', 'o']
        };
        return text == meant || text == whole;
    }
    distance(&text, &meant) <= meant.len() / 10
}

/// Edits between two texts.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

/// A pasted path of a picture the host stored, as the agents take it.
fn picture(pasted: &str) -> bool {
    let path = pasted.trim().trim_matches('\'').to_lowercase();
    path.starts_with('/')
        && !path.contains('\n')
        && [".png", ".jpg"].iter().any(|e| path.ends_with(e))
}

impl Agent {
    pub(crate) fn new(spec: AgentSpec, folder: &str, now: f64, news: &mut News) -> Self {
        let mut agent = Self {
            folder: short(folder),
            step: 0,
            entered: now,
            now,
            printed: 0,
            transcript: spec.past.iter().cloned().collect(),
            typed: String::new(),
            pictures: 0,
            picked: 0,
            reader: Reader::default(),
            size: spec.size.unwrap_or(SIZE),
            watched: false,
            fresh: Vec::new(),
            drawn: None,
            made_of: None,
            output: String::new(),
            spec,
        };
        agent.enter(now, news);
        agent
    }

    pub(crate) fn phase(&self) -> Phase {
        if self.spec.app.is_empty() {
            return Phase::Shell;
        }
        match self.spec.plan.get(self.step) {
            Some(Step::Work { .. } | Step::Hold) => Phase::Working,
            Some(Step::Ask(_)) => Phase::Waiting,
            Some(Step::Done { .. }) => Phase::Done,
            Some(Step::Fail { .. }) => Phase::Failed,
            Some(Step::Idle) | None => Phase::Idle,
        }
    }

    pub(crate) fn question(&self) -> Option<&Question> {
        match self.spec.plan.get(self.step) {
            Some(Step::Ask(question)) if !self.spec.app.is_empty() => Some(question),
            _ => None,
        }
    }

    pub(crate) fn size(&self) -> (u16, u16) {
        self.size
    }

    /// Text in the input line that was never sent.
    pub(crate) fn unsent(&self) -> &str {
        &self.typed
    }

    /// The status report herdr-core would list, `None` for a shell.
    pub(crate) fn status(&self) -> Option<serde_json::Value> {
        let state = match self.phase() {
            Phase::Shell => return None,
            Phase::Working => "working",
            Phase::Waiting => "blocked",
            Phase::Done => "done",
            Phase::Failed => "error",
            Phase::Idle => "idle",
        };
        let (kind, msg) = match self.spec.plan.get(self.step) {
            Some(Step::Ask(q)) => (Some(q.kind.clone()), q.msg.clone()),
            Some(Step::Done { msg } | Step::Fail { msg }) => (None, msg.clone()),
            _ => (None, String::new()),
        };
        Some(serde_json::json!({
            "app": self.spec.app, "state": state, "kind": kind, "msg": msg,
            "title": self.spec.title,
        }))
    }

    /// Moves the plan to `now`; what changed goes to `news` with the second
    /// it was planned for, however late somebody looks.
    pub(crate) fn advance(&mut self, now: f64, news: &mut News) {
        self.now = now;
        while let Some(Step::Work { secs, lines }) = self.spec.plan.get(self.step)
            && !self.spec.app.is_empty()
        {
            let secs = *secs;
            let share = ((now - self.entered) / secs.max(0.001)).clamp(0.0, 1.0);
            let due = (share * lines.len() as f64) as usize;
            let ready = lines.get(self.printed..due).unwrap_or_default().to_vec();
            self.printed = self.printed.max(due);
            for line in ready {
                self.print(line);
            }
            if now - self.entered < secs {
                break;
            }
            self.go(self.step + 1, self.entered + secs, news);
        }
        self.flush();
    }

    /// The app lists the whole fleet: a plan that waited for it goes on.
    pub(crate) fn begin(&mut self, now: f64, news: &mut News) {
        if matches!(self.spec.plan.get(self.step), Some(Step::Hold)) {
            self.go(self.step + 1, now, news);
        }
    }

    fn go(&mut self, step: usize, at: f64, news: &mut News) {
        self.step = step;
        self.entered = at;
        self.printed = 0;
        self.picked = 0;
        self.enter(at, news);
    }

    fn enter(&mut self, at: f64, news: &mut News) {
        let phase = self.phase();
        if phase != Phase::Shell {
            match self.spec.plan.get(self.step).cloned() {
                // Text is asked for in the transcript, a choice in the block.
                Some(Step::Ask(question)) if question.options.is_empty() => {
                    for line in question.screen {
                        self.print(line);
                    }
                }
                Some(Step::Done { msg }) if !msg.is_empty() => {
                    let mark = if self.spec.app == "codex" {
                        "•"
                    } else {
                        "●"
                    };
                    self.print(format!("{mark} {msg}"));
                }
                Some(Step::Fail { msg }) => {
                    let mark = if self.spec.app == "codex" {
                        "■"
                    } else {
                        "  ⎿ "
                    };
                    self.print(format!("\x1b[31m{mark} {msg}\x1b[0m"));
                }
                _ => {}
            }
        }
        news.push((at, Happened::Phase { phase }));
    }

    fn print(&mut self, line: String) {
        if self.watched {
            self.fresh.push(line.clone());
        }
        if self.transcript.len() == HISTORY {
            self.transcript.pop_front();
        }
        self.transcript.push_back(line);
    }

    fn seconds(&self) -> u64 {
        (self.now - self.entered).max(0.0) as u64
    }

    /// Whether the block drawn last was made of the same parts.
    fn unchanged(&self) -> bool {
        let same = |parts: &Parts| {
            (parts.step, parts.entered) == (self.step, self.entered)
                && (parts.seconds, parts.picked) == (self.seconds(), self.picked)
                && (&parts.typed, parts.cols) == (&self.typed, self.size.0)
        };
        self.drawn.is_some() && self.made_of.as_ref().is_some_and(same)
    }

    fn parts(&self) -> Parts {
        Parts {
            step: self.step,
            entered: self.entered,
            seconds: self.seconds(),
            picked: self.picked,
            typed: self.typed.clone(),
            cols: self.size.0,
        }
    }

    fn block(&self) -> Block {
        let phase = self.phase();
        Face {
            app: &self.spec.app,
            phase,
            question: self.question(),
            picked: self.picked,
            typed: &self.typed,
            seconds: self.seconds(),
            folder: &self.folder,
            cols: usize::from(self.size.0),
            rows: usize::from(self.size.1),
        }
        .block()
    }

    fn rows_of(&self, line: &str) -> Vec<String> {
        if self.spec.app.is_empty() {
            return vec![line.to_owned()]; // the terminal wraps a shell's output
        }
        transcript(line, usize::from(self.size.0))
    }

    /// Sends the viewers what changed since the last flush.
    fn flush(&mut self) {
        if !self.watched || (self.fresh.is_empty() && self.unchanged()) {
            return;
        }
        let block = self.block();
        self.made_of = Some(self.parts());
        if self.fresh.is_empty() && self.drawn.as_ref() == Some(&block) {
            return;
        }
        let rows = usize::from(self.size.1);
        let old = self.drawn.take().filter(|old| old.rows.len() < rows);
        let Some(old) = old.filter(|_| block.rows.len() < rows) else {
            self.output = self.paint(true);
            return;
        };
        let mut out = String::from("\x1b[?2026h\r");
        let above = old.cursor.map_or(old.rows.len() - 1, |(row, _)| row);
        if above > 0 {
            out.push_str(&format!("\x1b[{above}A"));
        }
        out.push_str("\x1b[J");
        for line in std::mem::take(&mut self.fresh) {
            for row in self.rows_of(&line) {
                out.push_str(&row);
                out.push_str("\x1b[0m\r\n");
            }
        }
        out.push_str(&draw(&block));
        out.push_str("\x1b[?2026l");
        self.drawn = Some(block);
        self.output.push_str(&out);
    }

    /// The whole screen, for a new viewer or after a new size. Without
    /// `history` only what fits it.
    pub(crate) fn paint(&mut self, history: bool) -> String {
        self.watched = true;
        self.fresh.clear();
        let block = self.block();
        let room = usize::from(self.size.1).saturating_sub(block.rows.len());
        let mut lines: Vec<String> = Vec::new();
        for line in self.transcript.iter().rev() {
            if !history && lines.len() >= room {
                break;
            }
            lines.extend(self.rows_of(line).into_iter().rev());
        }
        if !history {
            lines.truncate(room);
        }
        let mut out = String::from("\x1b[?2026h\x1b[?2004h\x1b[2J\x1b[3J\x1b[H");
        for row in lines.iter().rev() {
            out.push_str(row);
            out.push_str("\x1b[0m\r\n");
        }
        out.push_str(&draw(&block));
        out.push_str("\x1b[?2026l");
        self.drawn = Some(block);
        out
    }

    /// The active viewer's size; the program draws again after a change.
    pub(crate) fn resize(&mut self, size: (u16, u16)) {
        if self.size == size || size.0 == 0 || size.1 == 0 {
            return;
        }
        self.size = size;
        if self.watched {
            self.output = self.paint(true);
        }
    }

    /// Nobody shows this terminal any more.
    pub(crate) fn unwatch(&mut self) {
        self.watched = false;
        self.drawn = None;
        self.fresh.clear();
        self.output.clear();
    }

    pub(crate) fn take_output(&mut self) -> String {
        std::mem::take(&mut self.output)
    }

    /// Bytes from a viewer's terminal.
    pub(crate) fn input(&mut self, bytes: &[u8], now: f64, news: &mut News) {
        self.now = now;
        for key in self.reader.read(bytes) {
            if self.question().is_some_and(|q| !q.options.is_empty()) {
                self.choose(key, now, news);
            } else {
                self.edit(key, now, news);
            }
        }
        self.flush();
    }

    /// Keys while numbered options are on the screen. A digit acts at once,
    /// as in the real programs; what else is typed goes nowhere.
    fn choose(&mut self, key: Key, now: f64, news: &mut News) {
        let Some(question) = self.question() else {
            return;
        };
        let count = question.options.len();
        let no = question.no;
        let letters = question.kind == "permission" && self.spec.app != "gemini";
        let mut stray = 0;
        match key {
            Key::Up => self.picked = self.picked.saturating_sub(1),
            Key::Down => self.picked = (self.picked + 1).min(count - 1),
            Key::Enter => self.answer(self.picked + 1, now, news),
            Key::Escape => match no {
                Some(no) => self.answer(no, now, news),
                None => self.dismiss(now, news),
            },
            Key::Text(text) => {
                let mut chars = text.chars();
                let picked = chars.next().and_then(|c| match c {
                    '1'..='9' => Some(c as usize - '0' as usize),
                    'y' | 'Y' if letters => Some(1),
                    'n' | 'N' if letters => no,
                    _ => None,
                });
                match picked.filter(|n| *n <= count) {
                    Some(picked) => {
                        self.answer(picked, now, news);
                        // The rest reaches whatever the agent does next.
                        let rest: String = chars.collect();
                        if !rest.is_empty() {
                            self.edit(Key::Text(rest), now, news);
                        }
                    }
                    None => stray = text.chars().count(),
                }
            }
            Key::Paste(text) => stray = text.chars().count(),
            Key::Backspace | Key::Interrupt | Key::Other => stray = 1,
        }
        if stray > 0 {
            news.push((now, Happened::Stray { keys: stray }));
        }
    }

    /// Keys while an input line is on the screen.
    fn edit(&mut self, key: Key, now: f64, news: &mut News) {
        let working = self.phase() == Phase::Working;
        match key {
            Key::Text(text) => self.typed.push_str(&text),
            Key::Paste(text) if picture(&text) && !self.spec.app.is_empty() => {
                self.pictures += 1;
                self.typed.push_str(&format!("[Image #{}] ", self.pictures));
            }
            Key::Paste(text) => self.typed.push_str(&text),
            Key::Backspace => {
                if self.typed.pop().is_none() {
                    news.push((now, Happened::Stray { keys: 1 }));
                }
            }
            Key::Escape | Key::Interrupt if working => {
                self.print("  ⎿  Interrupted · What should the agent do instead?".into());
                self.spec.plan.insert(self.step + 1, Step::Idle);
                news.push((now, Happened::Interrupted));
                self.go(self.step + 1, now, news);
            }
            Key::Interrupt => self.typed.clear(),
            Key::Enter if self.typed.trim().is_empty() => {
                news.push((now, Happened::Stray { keys: 1 }));
            }
            Key::Enter => self.submit(now, news),
            Key::Escape | Key::Up | Key::Down | Key::Other => {
                news.push((now, Happened::Stray { keys: 1 }));
            }
        }
    }

    fn submit(&mut self, now: f64, news: &mut News) {
        let typed = std::mem::take(&mut self.typed);
        let pictures = std::mem::take(&mut self.pictures);
        if self.spec.app.is_empty() {
            return self.run(typed.trim(), now, news);
        }
        self.print(format!("\x1b[2m❯ {typed}\x1b[0m"));
        let mut text = typed;
        for index in 1..=pictures {
            text = text.replace(&format!("[Image #{index}]"), "");
        }
        let text = text.trim().to_owned();
        if let Some(question) = self.question() {
            let right = question
                .text
                .as_ref()
                .is_some_and(|meant| says(&text, meant));
            let step = self.step;
            news.push((
                now,
                Happened::Answered {
                    step,
                    answer: text,
                    right,
                },
            ));
            return self.go(self.step + 1, now, news);
        }
        news.push((now, Happened::Prompted { text, pictures }));
        if self.phase() != Phase::Working {
            let work = Step::Work {
                secs: 900.0,
                lines: vec!["● Reading the code this is about first.".into()],
            };
            self.spec.plan.insert(self.step + 1, work);
            self.go(self.step + 1, now, news);
        }
    }

    /// A command line in a plain shell; the agent programs really start.
    fn run(&mut self, command: &str, now: f64, news: &mut News) {
        self.print(format!(
            "\x1b[34m{}\x1b[0m \x1b[32m❯\x1b[0m {command}",
            self.folder
        ));
        news.push((
            now,
            Happened::Ran {
                command: command.into(),
            },
        ));
        let program = command.split_whitespace().next().unwrap_or_default();
        match program {
            "claude" | "codex" | "gemini" => {
                self.spec.app = program.into();
                self.spec.plan = vec![Step::Idle];
                self.greet();
                news.push((
                    now,
                    Happened::Started {
                        app: program.into(),
                    },
                ));
                self.go(0, now, news);
            }
            "cd" | "clear" | "export" => {}
            _ => self.print(format!("zsh: command not found: {program}")),
        }
    }

    /// The first lines of an agent program.
    pub(crate) fn greet(&mut self) {
        let name = match self.spec.app.as_str() {
            "codex" => "OpenAI Codex",
            "gemini" => "Gemini CLI",
            _ => "Claude Code",
        };
        self.print(String::new());
        self.print(format!("\x1b[1m{name}\x1b[0m"));
        self.print(format!("\x1b[2m{}\x1b[0m", self.folder));
    }

    fn answer(&mut self, option: usize, now: f64, news: &mut News) {
        let Some(question) = self.question() else {
            return;
        };
        let chosen = question
            .options
            .get(option - 1)
            .cloned()
            .unwrap_or_default();
        let right = question.want == Some(option);
        let ends = question.no == Some(option);
        let step = self.step;
        // The question's block goes; one line of it stays.
        if let Some(asked) = question.screen.iter().find(|line| !line.trim().is_empty()) {
            let asked = asked.trim().to_owned();
            self.print(format!("● {asked}"));
        }
        self.print(format!("\x1b[2m  ⎿  {chosen}\x1b[0m"));
        news.push((
            now,
            Happened::Answered {
                step,
                answer: option.to_string(),
                right,
            },
        ));
        if ends {
            self.spec.plan.insert(step + 1, Step::Idle);
        }
        self.go(step + 1, now, news);
    }

    /// Escape on a question that has no "no": the agent is told nothing.
    fn dismiss(&mut self, now: f64, news: &mut News) {
        let step = self.step;
        self.print("\x1b[2m  ⎿  Declined to answer\x1b[0m".into());
        let answer = "esc".to_owned();
        news.push((
            now,
            Happened::Answered {
                step,
                answer,
                right: false,
            },
        ));
        self.spec.plan.insert(step + 1, Step::Idle);
        self.go(step + 1, now, news);
    }
}

/// A block at the cursor, which ends where the program's cursor stands.
fn draw(block: &Block) -> String {
    let mut out = block.rows.join("\x1b[0m\r\n");
    match block.cursor {
        Some((row, column)) => {
            let up = block.rows.len().saturating_sub(row + 1);
            if up > 0 {
                out.push_str(&format!("\x1b[{up}A"));
            }
            out.push('\r');
            if column > 0 {
                out.push_str(&format!("\x1b[{column}C"));
            }
            out.push_str("\x1b[?25h");
        }
        None => out.push_str("\x1b[?25l"),
    }
    out
}

#[path = "agent_tests.rs"]
mod tests;

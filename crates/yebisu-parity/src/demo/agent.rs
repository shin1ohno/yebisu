//! A made-up coding agent: it works through its script, asks before it runs
//! a command, and takes what a person writes.
use super::{
    draft::{CUT, Draft},
    keys::Key,
    line::{Line, Tone, headline, line, span},
    record::{AgentState, Status},
    script::{self, Act, Work},
    terminal::{Next, Reply},
    view::Region,
};
use std::collections::VecDeque;

/// Prompts that may wait while the agent works.
const MAX_WAITING: usize = 8;
/// Cells of the progress bar.
const BAR: usize = 20;

/// The agents the demo's shell can start.
const APPS: [&str; 4] = ["claude", "codex", "gemini", "opencode"];

/// The agent that the command `name` starts, with or without its folder.
pub(super) fn app(name: &str) -> Option<&'static str> {
    let name = name.rsplit('/').next().unwrap_or(name);
    APPS.into_iter().find(|app| *app == name)
}

/// An open permission question.
#[derive(Clone, Debug)]
struct Question {
    command: &'static str,
    selected: Choice,
}

/// The answers to a permission question, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Yes,
    Always,
    No,
}

impl Choice {
    const ALL: [Self; 3] = [Self::Yes, Self::Always, Self::No];

    /// The answer that `text` is, if it is one, also in the full-width
    /// letters of a Japanese keyboard.
    fn read(text: &str) -> Option<Self> {
        let narrow = |c: char| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
            c => c,
        };
        let text: String = text.trim().chars().take(4).map(narrow).collect();
        match text.to_lowercase().as_str() {
            "1" | "y" | "yes" => Some(Self::Yes),
            "2" => Some(Self::Always),
            "3" | "n" | "no" => Some(Self::No),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Yes => "1. Yes",
            Self::Always => "2. Yes, and don't ask again for this command",
            Self::No => "3. No, and say what to do instead (esc)",
        }
    }

    fn above(self) -> Self {
        match self {
            Self::Yes | Self::Always => Self::Yes,
            Self::No => Self::Always,
        }
    }

    fn below(self) -> Self {
        match self {
            Self::Yes => Self::Always,
            Self::Always | Self::No => Self::No,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Agent {
    status: Status,
    /// How many times it stopped working.
    pub(super) turn: u64,
    work: Work,
    question: Option<Question>,
    /// Commands run without asking from now on.
    trusted: bool,
    draft: Draft,
    waiting: VecDeque<String>,
    /// Ctrl-C was pressed with nothing written; the next one leaves.
    leaving: bool,
}

impl Agent {
    /// An agent in `state` that works on `title` and last said `msg`.
    pub(super) fn new(app: &str, state: AgentState, title: &str, msg: &str, turn: u64) -> Self {
        let blocked = state == AgentState::Blocked;
        Self {
            status: Status {
                app: app.to_owned(),
                state,
                msg: msg.to_owned(),
                progress: None,
                title: title.to_owned(),
            },
            turn,
            work: Work::new(),
            question: blocked.then_some(Question {
                command: script::TEST,
                selected: Choice::Yes,
            }),
            trusted: false,
            draft: Draft::default(),
            waiting: VecDeque::new(),
            leaving: false,
        }
    }

    /// An agent that was just started.
    pub(super) fn idle(app: &str, turn: u64) -> Self {
        Self::new(app, AgentState::Idle, "", "Ready", turn)
    }

    /// The same agent with `work` to do, `progress` percent done.
    pub(super) fn busy(mut self, work: Work, progress: Option<u8>) -> Self {
        self.work = work;
        self.status.progress = progress;
        self
    }

    pub(super) fn status(&self) -> Status {
        self.status.clone()
    }

    pub(super) fn due(&self) -> Option<u64> {
        self.work.front().map(|step| step.at_ms)
    }

    /// Does the next step.
    pub(super) fn step(&mut self, reply: &mut Reply) {
        let Some(step) = self.work.pop_front() else {
            return;
        };
        match step.act {
            Act::Say(lines) => reply.say_all(lines),
            Act::Progress(percent, msg) => {
                self.status.progress = Some(percent);
                self.status.msg = msg;
            }
            Act::Ask(command) if self.trusted => self.allow(command, step.at_ms),
            Act::Ask(command) => {
                self.status.state = AgentState::Blocked;
                self.status.msg = format!("Run {command}?");
                // Whoever is writing now did not see the question: the keys
                // and the Return on their way belong to the draft.
                let selected = if self.draft.is_empty() {
                    Choice::Yes
                } else {
                    Choice::No
                };
                self.question = Some(Question { command, selected });
            }
            Act::Finish(msg) => {
                self.stop(AgentState::Done, &msg);
                if let Some(prompt) = self.waiting.pop_front() {
                    self.start(&prompt, step.at_ms, reply);
                }
            }
        }
    }

    /// Stops working, which ends a turn.
    fn stop(&mut self, state: AgentState, msg: &str) {
        self.work.clear();
        self.turn += 1;
        self.rest(state, msg);
    }

    fn rest(&mut self, state: AgentState, msg: &str) {
        self.status.state = state;
        self.status.progress = None;
        msg.clone_into(&mut self.status.msg);
    }

    /// Starts on `prompt`.
    fn start(&mut self, prompt: &str, now_ms: u64, reply: &mut Reply) {
        reply.say_all(script::echo(prompt));
        let title = headline(prompt, 40);
        self.rest(AgentState::Working, &title);
        self.status.title = title;
        self.work = script::answer(prompt, now_ms);
    }

    /// Runs `command`.
    fn allow(&mut self, command: &str, now_ms: u64) {
        self.question = None;
        self.rest(AgentState::Working, &format!("Running {command}"));
        self.work = script::run_tests(now_ms);
    }

    /// Does not run the command.
    fn refuse(&mut self, reply: &mut Reply) {
        self.question = None;
        self.rest(AgentState::Idle, "Not run");
        reply.say(line(Tone::Warn, "  Not run. Say what to do instead."));
    }

    /// Stops the work.
    fn interrupt(&mut self, reply: &mut Reply) {
        self.stop(AgentState::Idle, "Interrupted");
        reply.say(line(
            Tone::Warn,
            "  Interrupted. What should happen instead?",
        ));
        self.unqueue();
    }

    /// Puts the prompts that waited in front of the draft: nothing runs them
    /// after a person stopped the agent.
    fn unqueue(&mut self) {
        if !self.waiting.is_empty() {
            let mut texts: Vec<String> = self.waiting.drain(..).collect();
            texts.push(self.draft.take());
            texts.retain(|text| !text.is_empty());
            self.draft.set(&texts.join("\n"));
        }
    }

    /// A person pressed `key`; `files` are the photos sent to the terminal.
    pub(super) fn key(&mut self, key: Key, files: &[String], now_ms: u64, reply: &mut Reply) {
        let leaving = std::mem::take(&mut self.leaving);
        let key = match key {
            Key::Paste(text) => Key::Paste(images(text, files)),
            key => key,
        };
        if self.question.is_some() {
            self.answer(key, now_ms, reply);
            return;
        }
        let working = self.status.state == AgentState::Working;
        match key {
            Key::Enter => self.send(now_ms, reply),
            Key::Esc if working => self.interrupt(reply),
            Key::Ctrl('c') if working => self.interrupt(reply),
            Key::Ctrl('c') if !self.draft.is_empty() => self.draft = Draft::default(),
            Key::Ctrl('c') if leaving => reply.next = Next::Shell,
            Key::Ctrl('c') => self.leaving = true,
            key => edit(&mut self.draft, &key),
        }
    }

    /// Return: sends the draft, or tries again after an error.
    fn send(&mut self, now_ms: u64, reply: &mut Reply) {
        let text = self.draft.text().trim().to_owned();
        let working = self.status.state == AgentState::Working;
        match text.as_str() {
            "" if self.status.state == AgentState::Error => {
                reply.say(line(Tone::Dim, "  Trying again."));
                self.rest(AgentState::Working, "Trying again");
                self.work = script::retry(now_ms);
            }
            "" => {}
            "/exit" | "/quit" => reply.next = Next::Shell,
            _ if working && self.waiting.len() == MAX_WAITING => {}
            _ if working => {
                self.waiting.push_back(text);
                self.draft = Draft::default();
            }
            _ => {
                self.draft = Draft::default();
                self.start(&text, now_ms, reply);
            }
        }
    }

    /// A key while a question is open. Text that is no answer is what to do
    /// instead, so writing something can never allow the command.
    fn answer(&mut self, key: Key, now_ms: u64, reply: &mut Reply) {
        let Some(question) = &mut self.question else {
            return;
        };
        let writing = question.selected == Choice::No && !self.draft.is_empty();
        let choice = match &key {
            Key::Esc | Key::Ctrl('c') => {
                // What was written stays, for the next prompt.
                self.refuse(reply);
                self.unqueue();
                return;
            }
            Key::Up => {
                question.selected = question.selected.above();
                return;
            }
            Key::Down => {
                question.selected = question.selected.below();
                return;
            }
            Key::Enter => question.selected,
            Key::Text(text) if !writing => match Choice::read(text) {
                Some(choice) => choice,
                None => {
                    if !text.trim().is_empty() {
                        question.selected = Choice::No;
                        self.draft.insert(text);
                    }
                    return;
                }
            },
            Key::Paste(text) if !writing => {
                match Choice::read(text) {
                    Some(choice) => question.selected = choice,
                    None => {
                        question.selected = Choice::No;
                        self.draft.insert(text);
                    }
                }
                return;
            }
            key => {
                if question.selected == Choice::No {
                    edit(&mut self.draft, key);
                }
                return;
            }
        };
        let command = question.command;
        match choice {
            Choice::Yes => self.allow(command, now_ms),
            Choice::Always => {
                self.trusted = true;
                self.allow(command, now_ms);
            }
            Choice::No => {
                self.refuse(reply);
                let instead = self.draft.take();
                if instead.trim().is_empty() {
                    self.unqueue();
                } else {
                    self.start(instead.trim(), now_ms, reply);
                }
            }
        }
    }

    /// The rows under what was said: a question, or the prompt.
    pub(super) fn region(&self, cols: u16) -> Region {
        let cols = usize::from(cols).saturating_sub(1);
        let mut region = Region::default();
        let rule = line(Tone::Dim, "─".repeat(cols.min(200)));
        if let Some(question) = &self.question {
            region.push(rule);
            region.push(line(Tone::Strong, "Bash command"));
            region.push(line(Tone::Accent, format!("  {}", question.command)));
            region.push(line(Tone::Plain, "Do you want to proceed?"));
            for choice in Choice::ALL {
                if choice == question.selected {
                    let marked = [span(Tone::Accent, "❯ "), span(Tone::Strong, choice.label())];
                    region.push(marked.to_vec());
                    region.row = region.lines.len() - 1;
                    region.before = line(Tone::Accent, "❯ ");
                } else {
                    region.push(line(Tone::Plain, format!("  {}", choice.label())));
                }
            }
            if !self.draft.is_empty() {
                let lead = line(Tone::Plain, "     ");
                let active = question.selected == Choice::No;
                region.draft(&self.draft, (&lead, &lead), cols, active);
            }
            if self.draft.cut {
                region.push(line(Tone::Dim, format!("  {CUT}")));
            }
            return region;
        }
        match self.status.state {
            AgentState::Working => region.push(self.working()),
            AgentState::Error => region.push(line(Tone::Bad, format!("✖ {}", self.status.msg))),
            _ => {}
        }
        region.push(rule);
        let (first, next) = (line(Tone::Accent, "❯ "), line(Tone::Plain, "  "));
        region.draft(&self.draft, (&first, &next), cols, true);
        region.push(line(Tone::Dim, self.hint()));
        region
    }

    fn working(&self) -> Line {
        let mut line = vec![span(Tone::Accent, format!("✳ {}… ", self.status.msg))];
        if let Some(percent) = self.status.progress {
            let full = usize::from(percent) * BAR / 100;
            let bar = "█".repeat(full.min(BAR)) + &"░".repeat(BAR.saturating_sub(full));
            line.push(span(Tone::Good, format!("{bar} {percent}% ")));
        }
        line.push(span(Tone::Dim, "(esc to interrupt)"));
        line
    }

    fn hint(&self) -> String {
        if self.draft.cut {
            format!("  {CUT}")
        } else if self.leaving {
            "  Press Ctrl-C again to leave".to_owned()
        } else if !self.waiting.is_empty() {
            format!("  {} waiting until this is done", self.waiting.len())
        } else if self.status.state == AgentState::Error && self.draft.is_empty() {
            "  Return tries again".to_owned()
        } else {
            "  Demo: no computer is connected".to_owned()
        }
    }
}

/// `text` with the path of each sent photo as a short mark. One path can
/// begin with another, so the longer ones go first.
fn images(text: String, files: &[String]) -> String {
    let mut numbered: Vec<_> = files.iter().enumerate().collect();
    numbered.sort_by_key(|(_, path)| std::cmp::Reverse(path.len()));
    numbered.into_iter().fold(text, |text, (at, path)| {
        text.replace(path.as_str(), &format!("[Image #{}]", at + 1))
    })
}

/// Keys that only change the text, the same in a prompt and in the shell.
pub(super) fn edit(draft: &mut Draft, key: &Key) {
    match key {
        Key::Text(text) | Key::Paste(text) => draft.insert(text),
        Key::Newline => draft.insert("\n"),
        Key::Backspace => draft.backspace(),
        Key::Delete | Key::Ctrl('d') => draft.delete(),
        Key::Left | Key::Ctrl('b') => draft.left(),
        Key::Right | Key::Ctrl('f') => draft.right(),
        Key::Home | Key::Ctrl('a') => draft.home(),
        Key::End | Key::Ctrl('e') => draft.end(),
        Key::Ctrl('k') => draft.delete_rest(),
        Key::Ctrl('u') => draft.delete_line(),
        Key::Ctrl('w') => draft.delete_word(),
        Key::Enter | Key::Up | Key::Down | Key::Esc | Key::Ctrl(_) => {}
    }
}

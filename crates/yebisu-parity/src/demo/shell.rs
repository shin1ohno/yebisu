//! A made-up shell: a line editor, a history, and a few commands with
//! prepared answers. It starts no program and reads no file.
use super::{
    agent::{app, edit},
    draft::{CUT, Draft},
    keys::Key,
    line::{Line, Tone, clean, line, span},
    script,
    terminal::{Next, Reply},
    view::Region,
};

/// Commands kept for the Up key, and lines run from one paste.
const MAX_HISTORY: usize = 50;
const MAX_COMMANDS: usize = 32;
/// The longest command that the history keeps, and the longest folder, in
/// bytes.
const MAX_KEPT: usize = 4 << 10;

const HELP: [&str; 6] = [
    "This is the demo herd: every answer here is prepared.",
    "  ls, pwd, echo, git status, cargo test",
    "  claude, codex    start an agent",
    "  clear, exit",
    "Try the inbox, the pane map and the swipes.",
    "Nothing you write leaves this device.",
];

#[derive(Clone, Debug)]
pub(super) struct Shell {
    machine: String,
    folder: String,
    draft: Draft,
    history: Vec<String>,
    /// The place in the history that the Up key reached.
    back: usize,
    /// What was written before the Up key.
    written: Draft,
}

impl Shell {
    pub(super) fn new(machine: &str, folder: &str) -> Self {
        Self {
            machine: machine.to_owned(),
            folder: clean(folder, MAX_KEPT).0,
            draft: Draft::default(),
            history: Vec::new(),
            back: 0,
            written: Draft::default(),
        }
    }

    /// The shell's program: each machine has its own.
    pub(super) fn name(&self) -> &'static str {
        if self.machine == super::MACHINE {
            "zsh"
        } else {
            "bash"
        }
    }

    fn prompt(&self) -> Line {
        let end = if self.name() == "zsh" { " % " } else { " $ " };
        vec![
            span(Tone::Good, format!("demo@{}", self.machine)),
            span(Tone::Plain, end),
        ]
    }

    /// The prompt and what is written after it.
    pub(super) fn region(&self, cols: u16) -> Region {
        let cols = usize::from(cols).saturating_sub(1);
        let mut region = Region::default();
        if self.draft.cut {
            region.push(line(Tone::Dim, CUT));
        }
        let prompt = if cols < 40 {
            line(Tone::Good, "% ")
        } else {
            self.prompt()
        };
        region.draft(&self.draft, (&prompt, &line(Tone::Dim, "> ")), cols, true);
        region
    }

    /// A person pressed `key`.
    pub(super) fn key(&mut self, key: Key, reply: &mut Reply) {
        match key {
            Key::Enter | Key::Newline => self.enter(reply),
            Key::Paste(text) => {
                // Only Return runs a pasted command.
                let text = text.trim_end_matches(['\r', '\n']);
                self.draft.insert(text);
            }
            Key::Up => self.recall(self.back + 1),
            Key::Down => self.recall(self.back.saturating_sub(1)),
            Key::Ctrl('c') => {
                self.repeat("^C", reply);
                self.draft = Draft::default();
                self.back = 0;
            }
            Key::Ctrl('d') if self.draft.is_empty() => reply.next = Next::Exit,
            Key::Ctrl('l') => reply.wipe(),
            key => edit(&mut self.draft, &key),
        }
    }

    fn recall(&mut self, back: usize) {
        let back = back.min(self.history.len());
        if back == self.back {
            return;
        }
        if self.back == 0 {
            self.written = std::mem::take(&mut self.draft);
        }
        self.back = back;
        match self.history.get(self.history.len() - back) {
            Some(text) => self.draft.set(text),
            None => self.draft = std::mem::take(&mut self.written),
        }
    }

    /// Prints the prompt with the draft and `end` behind it.
    fn repeat(&self, end: &str, reply: &mut Reply) {
        let text = format!("{}{end}", self.draft.text());
        for (at, text) in text.split('\n').take(MAX_COMMANDS).enumerate() {
            let lead = if at == 0 {
                self.prompt()
            } else {
                line(Tone::Dim, "> ")
            };
            reply.say([lead, line(Tone::Plain, text)].concat());
        }
    }

    fn enter(&mut self, reply: &mut Reply) {
        self.repeat("", reply);
        let text = self.draft.take();
        self.back = 0;
        if !text.trim().is_empty() && text.len() <= MAX_KEPT {
            if self.history.len() == MAX_HISTORY {
                self.history.remove(0);
            }
            self.history.push(text.clone());
        }
        for command in text.lines().map(str::trim).take(MAX_COMMANDS) {
            self.run(command, reply);
            if reply.next != Next::Same {
                return;
            }
        }
        let left = text.lines().count().saturating_sub(MAX_COMMANDS);
        if left > 0 {
            let left =
                format!("The demo runs {MAX_COMMANDS} at once: {left} more lines did not run");
            reply.say(line(Tone::Warn, left));
        }
    }

    fn run(&self, command: &str, reply: &mut Reply) {
        let (name, rest) = command
            .split_once(char::is_whitespace)
            .unwrap_or((command, ""));
        let rest = rest.trim();
        let mut say = |text: &str| reply.say(line(Tone::Plain, text));
        match (name, rest) {
            ("", _) => {}
            ("help", _) => HELP.iter().for_each(|text| say(text)),
            ("ls", _) => say("Cargo.toml  README.md  docs  src  tests"),
            ("pwd", _) => say(&self.folder),
            ("cd", _) => say("cd: the demo stays in this folder"),
            ("whoami", _) => say("demo"),
            ("hostname", _) => say(&self.machine),
            ("echo", text) => say(unquoted(text)),
            ("git", "status") => {
                say("On branch main");
                say("Changes not staged for commit:");
                reply.say(line(Tone::Bad, "  modified:   src/cart.rs"));
            }
            ("git", _) => say("git: the demo only knows git status"),
            ("cargo", text) if text.starts_with("test") => {
                say(&format!("     Running {}", script::TEST));
                reply.say(line(Tone::Good, "test result: ok. 12 passed; 0 failed"));
            }
            ("clear", _) => reply.wipe(),
            ("exit" | "logout", _) => reply.next = Next::Exit,
            (name, _) => match app(name) {
                Some(app) => reply.next = Next::Agent(app),
                None => say(&format!("{}: command not found: {name}", self.name())),
            },
        }
    }
}

/// `text` without the quotes around all of it.
fn unquoted(text: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|quote| text.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(text)
}

//! The simulated fleet as data: agents on hosts that work, ask, finish and
//! fail on a plan, and that act on what is typed to them. No clock, thread or
//! wire here: `host.rs` drives it with the simulated time.
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Lines kept per terminal; a repaint sends the last screenful.
const HISTORY: usize = 400;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct FleetSpec {
    pub(crate) hosts: Vec<HostSpec>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct HostSpec {
    pub(crate) name: String,
    /// Round trip to the host, milliseconds.
    #[serde(default = "default_rtt")]
    pub(crate) rtt_ms: u64,
    pub(crate) spaces: Vec<SpaceSpec>,
}

fn default_rtt() -> u64 {
    40
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct SpaceSpec {
    pub(crate) name: String,
    pub(crate) folder: String,
    /// The agents of each tab, side by side.
    pub(crate) tabs: Vec<Vec<AgentSpec>>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct AgentSpec {
    /// `claude`, `codex`, `gemini`; empty is a plain shell without a status.
    #[serde(default)]
    pub(crate) app: String,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) plan: Vec<Step>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", tag = "do")]
pub(crate) enum Step {
    /// Works for `secs`, printing `lines` spread over that time.
    Work {
        secs: f64,
        #[serde(default)]
        lines: Vec<String>,
    },
    /// Waits for an answer.
    Ask(Question),
    Done {
        #[serde(default)]
        msg: String,
    },
    Fail {
        #[serde(default)]
        msg: String,
    },
    /// Waits for a prompt; anything sent with Return starts work again.
    Idle,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Question {
    /// `permission`, `question` or `auth`, as herdr-core reports it.
    pub(crate) kind: String,
    /// The text the status report carries.
    pub(crate) msg: String,
    /// What the terminal shows above the options.
    #[serde(default)]
    pub(crate) screen: Vec<String>,
    /// Numbered options; none means that free text is asked for.
    #[serde(default)]
    pub(crate) options: Vec<String>,
    /// The right option (from 1), known to the task and never to the app.
    #[serde(default)]
    pub(crate) want: Option<usize>,
    /// The free text the owner means to send.
    #[serde(default)]
    pub(crate) text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Shell,
    Working,
    Waiting,
    Done,
    Failed,
    Idle,
}

/// What happened to an agent, for the score.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub(crate) enum Happened {
    Phase {
        phase: Phase,
    },
    /// An answer arrived while the agent waited; `right` when it is the one
    /// the task wants.
    Answered {
        answer: String,
        right: bool,
    },
    /// Keys that no question asked for.
    Stray {
        bytes: usize,
    },
    /// A prompt sent to an agent that was ready for one.
    Prompted {
        text: String,
    },
    /// The app shows this agent's terminal, at a size a person reads.
    Opened,
}

pub(crate) struct Agent {
    pub(crate) spec: AgentSpec,
    step: usize,
    entered: f64,
    printed: usize,
    history: VecDeque<String>,
    typed: String,
    picked: usize,
    /// Output for attached viewers since the last `take_output`.
    output: String,
    /// The question's block is on the screen, this many rows tall.
    block: usize,
    escape: Vec<u8>,
}

impl Agent {
    pub(crate) fn new(spec: AgentSpec, now: f64) -> Self {
        let mut agent = Self {
            spec,
            step: 0,
            entered: now,
            printed: 0,
            history: VecDeque::new(),
            typed: String::new(),
            picked: 0,
            output: String::new(),
            block: 0,
            escape: Vec::new(),
        };
        agent.enter();
        agent
    }

    pub(crate) fn phase(&self) -> Phase {
        if self.spec.app.is_empty() {
            return Phase::Shell;
        }
        match self.spec.plan.get(self.step) {
            Some(Step::Work { .. }) => Phase::Working,
            Some(Step::Ask(_)) => Phase::Waiting,
            Some(Step::Done { .. }) => Phase::Done,
            Some(Step::Fail { .. }) => Phase::Failed,
            Some(Step::Idle) | None => Phase::Idle,
        }
    }

    pub(crate) fn question(&self) -> Option<&Question> {
        match self.spec.plan.get(self.step) {
            Some(Step::Ask(question)) => Some(question),
            _ => None,
        }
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

    /// Moves the plan to `now`; what changed goes to `log`.
    pub(crate) fn advance(&mut self, now: f64, log: &mut Vec<Happened>) {
        loop {
            let Some(Step::Work { secs, lines }) = self.spec.plan.get(self.step).cloned() else {
                return;
            };
            let share = ((now - self.entered) / secs.max(0.001)).clamp(0.0, 1.0);
            let due = (share * lines.len() as f64) as usize;
            while self.printed < due {
                let line = lines[self.printed].clone();
                self.printed += 1;
                self.print(&line);
            }
            if now - self.entered < secs {
                return;
            }
            self.go(self.step + 1, self.entered + secs, log);
        }
    }

    fn go(&mut self, step: usize, now: f64, log: &mut Vec<Happened>) {
        self.step = step;
        self.entered = now;
        self.printed = 0;
        self.typed.clear();
        self.picked = 0;
        self.enter();
        log.push(Happened::Phase {
            phase: self.phase(),
        });
    }

    fn enter(&mut self) {
        match self.spec.plan.get(self.step).cloned() {
            Some(Step::Ask(question)) => {
                for line in &question.screen {
                    self.print(line);
                }
                self.draw_block();
            }
            Some(Step::Done { msg }) => self.print(&format!("\x1b[32m✔\x1b[0m {msg}")),
            Some(Step::Fail { msg }) => self.print(&format!("\x1b[31m✘ {msg}\x1b[0m")),
            _ => {}
        }
        if matches!(
            self.phase(),
            Phase::Shell | Phase::Done | Phase::Failed | Phase::Idle
        ) {
            self.output.push_str("\x1b[1m›\x1b[0m ");
        }
    }

    fn print(&mut self, line: &str) {
        self.erase_block();
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(line.to_owned());
        self.output.push('\r');
        self.output.push_str(line);
        self.output.push_str("\x1b[K\r\n");
    }

    fn block_text(&self) -> Option<String> {
        let question = self.question()?;
        let mut text = String::new();
        for (index, option) in question.options.iter().enumerate() {
            if index == self.picked {
                text.push_str(&format!("\x1b[36m❯ {}. {option}\x1b[0m\r\n", index + 1));
            } else {
                text.push_str(&format!("  {}. {option}\r\n", index + 1));
            }
        }
        if question.options.is_empty() {
            text.push_str(&format!("\x1b[1m›\x1b[0m {}", self.typed));
        }
        Some(text)
    }

    fn draw_block(&mut self) {
        self.erase_block();
        if let Some(text) = self.block_text() {
            self.block = text.matches("\r\n").count();
            self.output.push_str(&text);
        }
    }

    fn erase_block(&mut self) {
        if self.block > 0 {
            self.output
                .push_str(&format!("\r\x1b[{}A\x1b[J", self.block));
            self.block = 0;
        }
    }

    /// The whole screen for a new viewer of `rows` rows.
    pub(crate) fn paint(&self, rows: usize) -> String {
        let block = self.block_text().unwrap_or_default();
        let room = rows.saturating_sub(self.block + 2).max(1);
        let skip = self.history.len().saturating_sub(room);
        let mut text = String::from("\x1b[?2004h\x1b[2J\x1b[H");
        for line in self.history.iter().skip(skip) {
            text.push_str(line);
            text.push_str("\r\n");
        }
        if self.question().is_some() {
            text.push_str(&block);
        } else if self.phase() != Phase::Working {
            text.push_str(&format!("\x1b[1m›\x1b[0m {}", self.typed));
        }
        text
    }

    pub(crate) fn take_output(&mut self) -> String {
        std::mem::take(&mut self.output)
    }

    /// Bytes from a viewer's terminal.
    pub(crate) fn input(&mut self, bytes: &[u8], now: f64, log: &mut Vec<Happened>) {
        // Bracketed paste marks and arrow keys arrive as escape sequences.
        let mut text = std::mem::take(&mut self.escape);
        text.extend_from_slice(bytes);
        let mut plain = Vec::new();
        let mut at = 0;
        while at < text.len() {
            if text[at] != 0x1b {
                plain.push(text[at]);
                at += 1;
                continue;
            }
            self.keys(&std::mem::take(&mut plain), now, log);
            if text.get(at + 1) != Some(&b'[') {
                self.escape_key(now, log);
                at += 1;
                continue;
            }
            let end = text[at + 2..].iter().position(|b| (0x40..0x7f).contains(b));
            let Some(end) = end.map(|end| at + 2 + end) else {
                self.escape = text[at..].to_vec();
                return;
            };
            match text[end] {
                b'A' => self.pick(-1),
                b'B' => self.pick(1),
                _ => {}
            }
            at = end + 1;
        }
        self.keys(&plain, now, log);
    }

    fn pick(&mut self, by: isize) {
        let Some(count) = self.question().map(|q| q.options.len()).filter(|n| *n > 0) else {
            return;
        };
        self.picked = self.picked.saturating_add_signed(by).min(count - 1);
        self.draw_block();
    }

    fn escape_key(&mut self, now: f64, log: &mut Vec<Happened>) {
        if let Some(last) = self.question().map(|q| q.options.len()).filter(|n| *n > 0) {
            self.answer(last, now, log);
        }
    }

    fn keys(&mut self, bytes: &[u8], now: f64, log: &mut Vec<Happened>) {
        let mut stray = 0;
        for c in String::from_utf8_lossy(bytes).chars() {
            let options = self.question().map(|q| q.options.len());
            match (options, c) {
                (Some(count), _) if count > 0 => {
                    let picked = match c {
                        '1'..='9' => c as usize - '0' as usize,
                        '\r' | '\n' => self.picked + 1,
                        'y' | 'Y' => 1,
                        'n' | 'N' => count,
                        _ => 0,
                    };
                    if (1..=count).contains(&picked) {
                        self.answer(picked, now, log);
                    } else {
                        stray += c.len_utf8();
                    }
                }
                (Some(_), '\r' | '\n') => {
                    let text = std::mem::take(&mut self.typed);
                    let right = self.question().and_then(|q| q.text.as_ref()) == Some(&text);
                    self.finish_line();
                    log.push(Happened::Answered {
                        answer: text,
                        right,
                    });
                    self.go(self.step + 1, now, log);
                }
                (None, '\r' | '\n') => {
                    let text = std::mem::take(&mut self.typed);
                    self.finish_line();
                    match self.phase() {
                        Phase::Shell => self.output.push_str("\x1b[1m›\x1b[0m "),
                        Phase::Working => stray += 1,
                        _ => {
                            log.push(Happened::Prompted { text });
                            let work = Step::Work {
                                secs: 600.0,
                                lines: vec!["● Working on it…".into()],
                            };
                            self.spec.plan.insert(self.step + 1, work);
                            self.go(self.step + 1, now, log);
                        }
                    }
                }
                (_, '\x7f') => {
                    if self.typed.pop().is_some() {
                        self.output.push_str("\x08 \x08");
                    }
                }
                (_, c) if !c.is_control() => {
                    self.typed.push(c);
                    self.output.push(c);
                    if self.phase() == Phase::Working {
                        stray += c.len_utf8();
                    }
                }
                _ => {}
            }
        }
        if stray > 0 {
            log.push(Happened::Stray { bytes: stray });
        }
    }

    fn finish_line(&mut self) {
        self.output.push_str("\r\n");
    }

    fn answer(&mut self, option: usize, now: f64, log: &mut Vec<Happened>) {
        let Some(question) = self.question().cloned() else {
            return;
        };
        self.erase_block();
        let text = question
            .options
            .get(option - 1)
            .cloned()
            .unwrap_or_default();
        self.print(&format!("\x1b[2m  ⎿ {text}\x1b[0m"));
        log.push(Happened::Answered {
            answer: option.to_string(),
            right: question.want == Some(option),
        });
        self.go(self.step + 1, now, log);
    }
}

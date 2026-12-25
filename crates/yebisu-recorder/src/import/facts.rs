//! What a record says happened, for the night report: commands and how they
//! ended, commits, pull requests, questions, turns and limits.

use super::{proof::digest, text::clip};
use regex::Regex;
use serde::{Deserialize, Serialize};
use yebisu_recall::model::{Moment, Place};

/// Characters of a command, a question or a message inside a fact. The whole
/// text is in the lines at the fact's place.
pub(super) const MAX_FACT: usize = 400;
/// Commands whose result has not been read yet. More are never open at once.
const MAX_CALLS: usize = 64;
const MAX_PULLS: usize = 64;
/// Commits of one command. A longer list is not somebody's work of one night,
/// and stays in the lines.
const MAX_COMMITS: usize = 256;

/// One thing that happened, at the place whose lines show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub place: Place,
    pub kind: FactKind,
}

/// Every text is masked, on one line, and cut at 400 characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    /// The person, or the agent above this one, asked for something.
    Prompt {
        text: String,
    },
    /// A shell command ended. The place is its result; it began at `began`.
    Command {
        text: String,
        began: Moment,
        outcome: Outcome,
    },
    /// A command made a commit. `hash` is `None` when the output left it out
    /// (`-q`, or only its last lines were kept).
    Commit {
        hash: Option<String>,
        subject: String,
    },
    /// `pull` is its URL, or `#12` or nothing when the record only has that.
    PullRequest {
        pull: String,
        act: PullAct,
    },
    /// The agent waits for the person's answer to this.
    Asked {
        text: String,
    },
    Answered,
    /// The agent said this. The latest one before a turn ends is its result.
    Said {
        text: String,
    },
    /// The agent stopped working and waits. `text` is what the program showed
    /// when a limit or an error stopped it, else empty. A record that marks no
    /// ends is told so with the next prompt, at the place of the agent's last
    /// words; the same turn told again replaces the first.
    TurnEnded {
        turn: u64,
        how: TurnEnd,
        text: String,
    },
    /// From here on this many bytes of the record are missing, or an amount
    /// that nobody can tell: a damaged line, one above 16 MB, the end of a file
    /// above 1 GB, a file that cannot be read, an output that is gone.
    Unread {
        bytes: Option<u64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    /// The code is known when the record states it.
    Failed(Option<i32>),
    /// The person did not allow it.
    Refused,
    /// The person stopped it.
    Interrupted,
    /// It ended, and the record does not say how.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullAct {
    Created,
    Merged,
    /// The agent named it in what it said.
    Named,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    Finished,
    Interrupted,
    /// A usage or spending limit.
    Limit,
    Failed,
}

/// What a command is about to do, read from its text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Does {
    pub commits: bool,
    /// The commit is told to print nothing.
    pub quietly: bool,
    pub opens_pull: bool,
    /// The pull request it merges: a URL, `#12`, or empty for the branch's own.
    pub merges: Option<String>,
}

/// A tool call that waits for its result. Kept in the cursor, so it is masked
/// and short, and the ids of others are digests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Call {
    pub id: u64,
    /// The command; empty for a tool that is not a shell.
    pub text: String,
    pub began: Moment,
    pub does: Does,
    pub asks: bool,
    /// Codex's number of a process that outlives its first result.
    pub process: Option<i64>,
}

/// The calls and turns of one record file, between its lines and between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Turns {
    number: u64,
    open: bool,
    /// The model's message that was read last: one message is several lines.
    message: Option<u64>,
    /// Where the agent last spoke, when nothing has happened since: the end
    /// of the turn for records that do not mark one.
    spoke: Option<(Moment, u64)>,
    calls: Vec<Call>,
    /// Pull requests already told, so that each is told once per act.
    pulls: Vec<(u64, PullAct)>,
}

impl Turns {
    /// The person asked for something. Returns the end of a turn that the
    /// record did not mark.
    pub(super) fn prompted(&mut self) -> Option<(Moment, u64, FactKind)> {
        let ended = self
            .spoke
            .take()
            .and_then(|(at, seq)| Some((at, seq, self.end(TurnEnd::Finished, String::new())?)));
        self.works();
        ended
    }

    /// The agent works.
    pub(super) fn works(&mut self) {
        self.spoke = None;
        if !self.open {
            self.number += 1;
            self.open = true;
        }
    }

    /// The agent works on a message. One that goes on after its turn ended is
    /// not the start of another.
    pub(super) fn message(&mut self, id: &str) {
        let id = (!id.is_empty()).then(|| digest(id.as_bytes()));
        if id.is_none() || self.message != id {
            self.message = id;
            self.works();
        }
        self.spoke = None;
    }

    /// The agent spoke, and the record does not say whether it goes on.
    pub(super) fn spoke(&mut self, place: Place) {
        if self.open {
            self.spoke = Some((place.at, place.seq));
        }
    }

    /// A result arrived, so the agent goes on.
    pub(super) fn goes_on(&mut self) {
        self.spoke = None;
    }

    /// `None` when this turn's end is already told.
    pub(super) fn end(&mut self, how: TurnEnd, text: String) -> Option<FactKind> {
        self.spoke = None;
        std::mem::take(&mut self.open).then_some(FactKind::TurnEnded {
            turn: self.number,
            how,
            text,
        })
    }

    pub(super) fn call(&mut self, call: Call) {
        if self.calls.len() >= MAX_CALLS {
            self.calls.remove(0);
        }
        self.calls.push(call);
    }

    pub(super) fn result(&mut self, id: &str) -> Option<Call> {
        let id = digest(id.as_bytes());
        let at = self.calls.iter().rposition(|call| call.id == id)?;
        Some(self.calls.remove(at))
    }

    /// The command of a process that goes on after its first result.
    pub(super) fn process(&mut self, number: i64) -> Option<Call> {
        let at = self
            .calls
            .iter()
            .rposition(|call| call.process == Some(number))?;
        Some(self.calls.remove(at))
    }

    fn is_new(&mut self, pull: &str, act: PullAct) -> bool {
        if pull.is_empty() {
            return true;
        }
        let pull = digest(pull.as_bytes());
        let known =
            |(told, how): &(u64, PullAct)| *told == pull && (*how == act || act == PullAct::Named);
        if self.pulls.iter().any(known) {
            return false;
        }
        if self.pulls.len() >= MAX_PULLS {
            self.pulls.remove(0);
        }
        self.pulls.push((pull, act));
        true
    }
}

/// Reads the lines of one text while they pass.
#[derive(Debug)]
pub(super) enum Watch {
    Nothing,
    /// The lines of a command: what does it do? `until` is the word that ends
    /// the text it feeds to a program (`<<EOF`): that text is not run.
    Command {
        does: Does,
        until: Option<String>,
    },
    /// The output of a command that does this, and what it says was done.
    Output {
        does: Does,
        /// git's count of changed files: a commit whose own line was cut off.
        changed: bool,
        seen: Vec<FactKind>,
    },
    /// The agent's own words, and the pull requests they name.
    Speech(Vec<FactKind>),
}

impl Watch {
    pub(super) fn command() -> Self {
        Self::Command {
            does: Does::default(),
            until: None,
        }
    }

    /// What a command was found to do.
    pub(super) fn does(self) -> Does {
        match self {
            Self::Command { does, .. } => does,
            _ => Does::default(),
        }
    }

    pub(super) fn output(call: Option<&Call>) -> Self {
        match call {
            Some(call) if call.does != Does::default() => Self::Output {
                does: call.does.clone(),
                changed: false,
                seen: Vec::new(),
            },
            _ => Self::Nothing,
        }
    }

    /// The facts, once the text is over and the command is known to have
    /// `succeeded`. Each pull request is told once per act and file.
    pub(super) fn finish(self, turns: &mut Turns, succeeded: bool) -> Vec<FactKind> {
        let mut facts = match self {
            Self::Nothing | Self::Command { .. } => return Vec::new(),
            Self::Speech(seen) => seen,
            Self::Output {
                does,
                changed,
                mut seen,
            } => {
                let told = seen
                    .iter()
                    .any(|fact| matches!(fact, FactKind::Commit { .. }));
                if does.commits && !told && succeeded && (does.quietly || changed) {
                    seen.push(FactKind::Commit {
                        hash: None,
                        subject: String::new(),
                    });
                }
                if let Some(pull) = does.merges.filter(|_| succeeded) {
                    let act = PullAct::Merged;
                    seen.push(FactKind::PullRequest { pull, act });
                }
                seen
            }
        };
        facts.retain(|fact| match fact {
            FactKind::PullRequest { pull, act } => turns.is_new(pull, *act),
            _ => true,
        });
        facts
    }
}

/// Before a program's name where a shell runs it.
const RUN: &str = r"(?:^|[;&|({`]|\b(?:then|do|else|time|exec)\s)\s*(?:[A-Za-z_]\w*=\S*\s+)*";

/// The fixed patterns, compiled once. A line has at most 8 KiB, so none of
/// them needs a bound of its own.
#[derive(Debug)]
pub(super) struct Patterns {
    /// `<<WORD`, but not `<<<`.
    fed: Regex,
    commits: Regex,
    quietly: Regex,
    merges: Regex,
    commit_line: Regex,
    changed: Regex,
    pull_url: Regex,
    limit: Regex,
}

impl Patterns {
    pub(super) fn new() -> Result<Self, regex::Error> {
        Ok(Self {
            fed: Regex::new(r#"(?:^|[^<])<<-?\s*\\?['"]?([A-Za-z_][\w.-]*)"#)?,
            // Options may stand between the words: git -C dir commit.
            commits: Regex::new(r"\bgit\b[^|;&]*?\s(?:commit|cherry-pick|revert)(?:\s|$)")?,
            // What leaves no line of output is believed only as a command of
            // its own, not as a word in another one's arguments.
            quietly: Regex::new(&format!(
                r"{RUN}git\b[^|;&]*?\scommit\b[^|;&]*?\s(?:--quiet|-[a-zA-Z]*q[a-zA-Z]*)(?:\s|$)"
            ))?,
            merges: Regex::new(&format!(
                r"{RUN}gh pr merge\b(?:\s+-\S+)*(?:\s+#?([0-9]{{1,9}}|https://\S+))?"
            ))?,
            commit_line: Regex::new(r"^\s*\[[^\[\]]+ ([0-9a-f]{7,64})\] (.+)$")?,
            changed: Regex::new(r"^\s*[0-9]+ files? changed\b")?,
            pull_url: Regex::new(r"https://[\w.-]+/[\w.-]+/[\w.-]+/pull/[0-9]{1,9}")?,
            limit: Regex::new(concat!(
                r"(?i)\blimit reached\b",
                r"|\b(?:usage|session|weekly|hour|spend(?:ing)?|opus|sonnet) limit\b",
                r"|\bhit your\b.{0,40}\blimit\b",
                r"|\bout of (?:extra )?usage\b",
                r"|\bcredit balance is too low\b",
            ))?,
        })
    }

    /// Looks at one line, already masked.
    pub(super) fn look(&self, line: &str, watch: &mut Watch) {
        match watch {
            Watch::Nothing => {}
            Watch::Command { does, until } => self.look_at_command(line, does, until),
            Watch::Output {
                does,
                changed,
                seen,
            } => {
                if does.commits {
                    *changed = *changed || self.changed.is_match(line);
                    if seen.len() < MAX_COMMITS
                        && let Some(commit) = self.commit(line)
                    {
                        seen.push(commit);
                    }
                }
                // gh prints the new URL alone on its line; other tools put it
                // into JSON, where the first one is the request's own.
                let opened = does.opens_pull && line.contains("/pull/");
                if opened
                    && let Some(url) = self.pull_url.find(line)
                    && (url.as_str() == line.trim()
                        || line.trim_start().starts_with(['{', '"', '[']))
                {
                    seen.push(FactKind::PullRequest {
                        pull: clip(url.as_str(), MAX_FACT),
                        act: PullAct::Created,
                    });
                    does.opens_pull = false;
                }
            }
            Watch::Speech(seen) => {
                if line.contains("/pull/") && seen.len() < MAX_PULLS {
                    let named = self.pull_url.find_iter(line).take(8);
                    seen.extend(named.map(|url| FactKind::PullRequest {
                        pull: clip(url.as_str(), MAX_FACT),
                        act: PullAct::Named,
                    }));
                }
            }
        }
    }

    fn look_at_command(&self, line: &str, does: &mut Does, until: &mut Option<String>) {
        if let Some(end) = until {
            if line.trim() == end {
                *until = None;
            }
            return;
        }
        if line.contains("git") {
            does.commits = does.commits || self.commits.is_match(line);
            does.quietly = does.quietly || self.quietly.is_match(line);
        }
        if line.contains("gh pr") {
            does.opens_pull = does.opens_pull || line.contains("gh pr create");
            if does.merges.is_none()
                && let Some(merge) = self.merges.captures(line)
            {
                does.merges = Some(merge.get(1).map_or_else(String::new, |pull| {
                    let pull = pull.as_str();
                    if pull.starts_with("https") {
                        clip(pull, MAX_FACT)
                    } else {
                        format!("#{pull}")
                    }
                }));
            }
        }
        if line.contains("<<") {
            *until = self
                .fed
                .captures(line)
                .and_then(|word| word.get(1))
                .map(|word| word.as_str().to_owned());
        }
    }

    fn commit(&self, line: &str) -> Option<FactKind> {
        let found = self.commit_line.captures(line)?;
        Some(FactKind::Commit {
            hash: Some(found.get(1)?.as_str().to_owned()),
            subject: clip(found.get(2)?.as_str(), MAX_FACT),
        })
    }

    /// Whether a message of the program is about a usage or spending limit.
    pub(super) fn is_limit(&self, message: &str) -> bool {
        self.limit.is_match(message)
    }
}

/// The code a program's own header states, near the start of a result.
pub(super) fn exit_code(head: &str) -> Option<i32> {
    const HEADERS: [&str; 3] = ["Exit code ", "Exit code: ", "Process exited with code "];
    head.lines()
        .take(8)
        .take_while(|line| *line != "Output:")
        .find_map(|line| {
            let rest = HEADERS
                .iter()
                .find_map(|header| line.trim_start().strip_prefix(header))?;
            let digits = rest.trim_start_matches(':').trim();
            digits.split_whitespace().next()?.parse().ok()
        })
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;

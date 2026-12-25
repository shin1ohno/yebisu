//! Adapters. Each one turns a request of its agent into an [`Ask`], and writes
//! an accepted answer in the exact form that agent expects. They do no IO: the
//! caller passes bytes in and carries bytes out.
//!
//! Everything in a request is untrusted. It is limited in size before it is
//! parsed, shown only as cleaned text, and what cannot be answered without
//! doubt is shown without any choice.

pub mod claude;
pub mod codex;
pub mod diff;
mod questions;
pub mod turn_end;

use crate::{
    Error, Result,
    ask::{Ask, MAX_EVIDENCE},
    card::{Choice, Effect, Kind, Part, Reply},
    desk::Commit,
    policy::{Policy, Risk},
    text,
    trust::Level,
};
use serde_json::{Map, Value};
use std::fmt;

/// Larger requests are refused before they are parsed.
pub const MAX_PAYLOAD: usize = 4 * 1024 * 1024;
/// More of a body is not prepared; a card holds far less and says it was cut.
const MAX_SHOWN: usize = 8 * 1024;
/// More of an agent's own words is not put in front of a body: they must not
/// push out what they are about. The evidence has all of them.
const MAX_REASON: usize = 240;

/// A question for the devices, and the way back.
#[derive(Clone)]
pub struct Prepared<R> {
    pub ask: Ask,
    pub responder: R,
}

/// Names no content, so a log line can never carry a question.
impl<R: fmt::Debug> fmt::Debug for Prepared<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Prepared")
            .field("kind", &self.ask.kind)
            .field("responder", &self.responder)
            .finish_non_exhaustive()
    }
}

/// The identifier of the choice with this number, counted over all parts.
fn id(number: usize) -> String {
    format!("c{}", number + 1)
}

/// The last folder of a path, for a person.
fn place(folder: &str) -> String {
    let last = folder.split(['/', '\\']).rfind(|name| !name.is_empty());
    trimmed(last.unwrap_or(folder))
}

/// Cleaned, and short enough to keep; [`crate::card::Draft`] cuts it to size.
fn trimmed(value: &str) -> String {
    text::cut(&text::clean(value), MAX_SHOWN).0
}

/// Cleaned evidence, and whether it had to be cut.
fn evidence(value: &str) -> (String, bool) {
    text::cut(&text::clean(value), MAX_EVIDENCE)
}

/// A path on one line in which every character can be told, also two blanks.
fn exact_path(path: &str) -> String {
    text::clean(path).replace('\n', "␊")
}

/// The path as seen from the agent's folder.
fn shown_path(path: &str, folder: &str) -> String {
    let inside = path
        .strip_prefix(folder.trim_end_matches('/'))
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !folder.is_empty() && !rest.is_empty());
    exact_path(inside.unwrap_or(path))
}

/// `body` behind the agent's own words about it, if there are any.
fn explained(reason: &str, body: &str) -> String {
    let (reason, _) = text::cut(&text::clean_line(reason), MAX_REASON);
    if reason.is_empty() {
        return body.to_owned();
    }
    format!("{EXPLANATION}: {reason}\n{body}")
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

const EXPLANATION: &str = "エージェントの説明";
const FOLDER: &str = "フォルダ";

/// The arguments of a tool, by where a person finds them.
#[derive(Clone, Copy)]
struct Arguments<'a> {
    /// Shown by their own means.
    shown: &'a [&'a str],
    /// Known not to change what is allowed; the evidence lists them.
    minor: &'a [&'a str],
}

/// Facts about a call, one per line, in front of its evidence. A value never
/// spans lines, so it cannot pass for the next fact.
#[derive(Default)]
struct Facts(String);

impl Facts {
    fn add(&mut self, name: &str, value: &str) {
        let value = text::clean_line(value);
        if !value.is_empty() {
            self.0.push_str(&format!("{name}: {value}\n"));
        }
    }

    fn path(&mut self, name: &str, path: &str) {
        if !path.is_empty() {
            self.note(&format!("{name}: {}", exact_path(path)));
        }
    }

    fn note(&mut self, sentence: &str) {
        self.0.push_str(sentence);
        self.0.push('\n');
    }

    /// Every argument that was not shown elsewhere. Returns a line for the body
    /// with those this program does not know: they may change what is allowed.
    fn rest(&mut self, input: &Map<String, Value>, arguments: Arguments<'_>) -> Option<String> {
        const NAME: &str = "その他の引数";
        let without = |known: &[&[&str]]| -> Option<String> {
            let rest: Map<String, Value> = input
                .iter()
                .filter(|(name, _)| !known.iter().any(|known| known.contains(&name.as_str())))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            (!rest.is_empty()).then(|| compact(&Value::Object(rest)))
        };
        self.add(NAME, &without(&[arguments.shown])?);
        let unknown = without(&[arguments.shown, arguments.minor])?;
        let line = text::clean_line(&unknown);
        Some(format!("{NAME}: {}\n", trimmed(&line)))
    }

    /// The facts, a blank line, and `content` to the very end.
    fn before(self, content: &str) -> String {
        if self.0.is_empty() {
            return content.to_owned();
        }
        format!("{}\n{content}", self.0)
    }
}

/// One call or plan that waits for permission.
struct Permission<'a> {
    agent: &'a str,
    folder: &'a str,
    kind: Kind,
    title: String,
    body: String,
    /// Without a full stop; a warning may follow.
    question: &'a str,
    allow: &'a str,
    deny: &'a str,
    evidence: String,
    risk: Option<Risk>,
    /// What allowing does: this one call, or more than that.
    effect: Effect,
    /// False when the devices could not show what would be allowed.
    can_allow: bool,
    reply: Reply,
}

impl Permission<'_> {
    fn ask(self, policy: &Policy) -> Ask {
        let (evidence, cut) = evidence(&self.evidence);
        let unseen = cut && self.kind != Kind::Plan;
        let mut choices = Vec::new();
        if self.can_allow {
            let need = policy.need_for(self.effect, self.risk);
            choices.push(Choice {
                id: id(0),
                label: self.allow.to_owned(),
                effect: self.effect,
                need: if unseen { Level::Presence } else { need },
            });
        }
        choices.push(Choice {
            id: id(1),
            label: self.deny.to_owned(),
            effect: Effect::Deny,
            need: policy.need_for(Effect::Deny, self.risk),
        });
        let warning = self
            .risk
            .map(|risk| format!("。注意: {}", risk.label()))
            .unwrap_or_default();
        Ask {
            agent: self.agent.to_owned(),
            place: place(self.folder),
            kind: self.kind,
            title: trimmed(&self.title),
            body: trimmed(&self.body),
            parts: vec![Part {
                header: String::new(),
                text: format!("{}{warning}", self.question),
                multi: false,
                custom: false,
                choices,
            }],
            reply: self.reply,
            evidence,
        }
    }
}

/// How a permission was answered.
#[derive(Debug, PartialEq, Eq)]
enum Verdict<'a> {
    Allow,
    Deny,
    /// Denied with the person's words.
    Said(&'a str),
}

/// Reads the answer to a [`Permission`].
fn verdict(commit: &Commit, can_allow: bool) -> Result<Verdict<'_>> {
    if let Some(reply) = &commit.reply {
        return match commit.answers.as_slice() {
            [] => Ok(Verdict::Said(reply)),
            _ => Err(Error::Shape("answer")),
        };
    }
    let [answer] = commit.answers.as_slice() else {
        return Err(Error::Shape("answer"));
    };
    match (answer.choices.as_slice(), &answer.text) {
        ([choice], None) if *choice == id(0) && can_allow => Ok(Verdict::Allow),
        ([choice], None) if *choice == id(1) => Ok(Verdict::Deny),
        _ => Err(Error::Shape("answer")),
    }
}

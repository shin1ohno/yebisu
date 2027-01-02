//! An adapter that knows just enough: `tool_input.command` is the question,
//! `c1` allows, `c2` denies, `bad` has no expression, `long:N` allows with an
//! echo of N bytes. `removed:c1` comes from a device that was removed since.

use serde_json::{Value, json};
use tokio::sync::oneshot;
use yebisu_bell::source::{
    HandOff,
    claude::{Adapter, Question},
};
use yebisu_bell_core::{
    answer::PartAnswer,
    ask::Ask,
    card::{Choice, Effect, Kind, Part, Reply},
    desk::{Commit, HandOver},
    id::{QuestionId, RequestId},
    trust::Level,
};

#[path = "../support/rights.rs"]
mod rights;

pub struct Fake;

impl Adapter for Fake {
    /// Every question mark asks.
    fn turn_ended(&self, payload: &[u8]) -> Option<Ask> {
        let payload: Value = serde_json::from_slice(payload).ok()?;
        let message = payload["last_assistant_message"].as_str()?;
        message.ends_with('?').then(|| Ask {
            agent: "claude".into(),
            place: String::new(),
            kind: Kind::Text,
            title: String::new(),
            body: message.to_owned(),
            parts: Vec::new(),
            reply: Reply::None,
            evidence: message.to_owned(),
        })
    }

    fn understand(&self, payload: &[u8]) -> Option<Question> {
        let payload: Value = serde_json::from_slice(payload).ok()?;
        let command = payload["tool_input"]["command"].as_str()?.to_owned();
        let choice = |id: &str, label: &str, effect, need| Choice {
            id: id.into(),
            label: label.into(),
            effect,
            need,
        };
        let part = Part {
            header: String::new(),
            text: "Allow this command?".into(),
            multi: false,
            custom: false,
            choices: vec![
                choice("c1", "Allow once", Effect::Allow, Level::Unlocked),
                choice("c2", "Deny", Effect::Deny, Level::Locked),
            ],
        };
        let terminal_only = command.starts_with("terminal ");
        Some(Question {
            ask: Ask {
                agent: "claude".into(),
                place: "test".into(),
                kind: Kind::Approval,
                title: "Bash".into(),
                evidence: command.clone(),
                body: command,
                parts: vec![part],
                reply: Reply::None,
            },
            answer: (!terminal_only).then(|| Box::new(line) as _),
        })
    }
}

fn line(commit: &Commit) -> Option<String> {
    let choice = commit.answers.first()?.choices.first()?;
    let decision = match choice.split_once(':') {
        Some(("long", length)) => {
            let echo = "x".repeat(length.parse().ok()?);
            json!({"behavior": "allow", "updatedInput": {"command": echo}})
        }
        _ if choice == "c1" => json!({"behavior": "allow"}),
        _ if choice == "c2" => json!({"behavior": "deny", "message": "いいえ"}),
        _ => return None,
    };
    let output = json!({"hookEventName": "PermissionRequest", "decision": decision});
    Some(json!({ "hookSpecificOutput": output }).to_string())
}

pub fn hand_off(choice: &str) -> (HandOff, oneshot::Receiver<HandOver>) {
    let (done, result) = oneshot::channel();
    let (choice, right) = match choice.strip_prefix("removed:") {
        Some(choice) => (choice, rights::removed()),
        None => (choice, rights::lasting()),
    };
    let commit = Commit {
        question: QuestionId::from_bytes([1; 16]),
        device: rights::DEVICE,
        request: RequestId::from_bytes([3; 16]),
        level: Level::Unlocked,
        answers: vec![PartAnswer {
            choices: vec![choice.to_owned()],
            text: None,
        }],
        reply: None,
    };
    let hand_off = HandOff {
        commit,
        right,
        done,
    };
    (hand_off, result)
}

//! Joins the listener to `yebisu_bell_core::agent::claude`, which understands
//! Claude Code's requests and writes its answers, and to the Herdr source,
//! which knows the terminals.

use super::{
    claude::{Adapter, Answering, Locate, Place, Question, Subagents},
    herdr::Claims,
};
use crate::herdr::locate::{Locator, Whereabouts};
use std::{io::Read as _, path::Path, sync::Arc};
use yebisu_bell_core::{
    agent::claude::{Payload, Reason, must_not_hold, prepare_with, turn_ended},
    ask::Ask,
    policy::{Hold, Policy},
};

/// A larger file is not compared; the card then shows the change alone.
const MAX_FILE: u64 = 1024 * 1024;

/// Understands requests under the owner's policy.
#[derive(Clone, Debug)]
pub struct ClaudeAdapter(pub Policy);

impl Adapter for ClaudeAdapter {
    fn understand(&self, payload: &[u8]) -> Option<Question> {
        let payload = Payload::parse(payload).ok()?;
        match must_not_hold(&payload) {
            // Whether a subagent's hook may wait is the listener's decision.
            None | Some(Reason::Subagent) => {}
            Some(Reason::OtherEvent | Reason::NoPrompt) => return None,
        }
        let current = payload.changed_file().and_then(text_of);
        let prepared = prepare_with(&payload, &self.0, current.as_deref()).ok()?;
        let responder = prepared.responder;
        let answer = responder
            .is_answerable()
            .then(|| Box::new(move |commit: &_| responder.respond(commit).ok()) as Answering);
        Some(Question {
            ask: prepared.ask,
            answer,
        })
    }

    fn turn_ended(&self, payload: &[u8]) -> Option<Ask> {
        turn_ended(payload, self.0.turn_end)
    }
}

/// The text of a file as it is now, for the diff on the devices.
fn text_of(path: &str) -> Option<String> {
    let path = Path::new(path);
    // Opening a pipe would wait for its writer.
    let regular = path.is_absolute() && std::fs::metadata(path).is_ok_and(|file| file.is_file());
    if !regular {
        return None;
    }
    let mut text = String::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_FILE + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_FILE).then_some(text)
}

impl From<Hold> for Subagents {
    fn from(hold: Hold) -> Self {
        match hold {
            Hold::Away => Self::Away,
            Hold::Always => Self::Always,
            Hold::Never => Self::Never,
        }
    }
}

/// Names the terminal of a question, and claims it for as long as the question
/// is open: the Herdr source would only say that something waits there.
pub fn locate(locator: Locator, claims: Claims) -> Locate {
    Arc::new(move |env, agent| {
        let (locator, claims) = (locator.clone(), claims.clone());
        Box::pin(async move {
            let whereabouts = Whereabouts::from_env(|name| env.get(name).map(Into::into));
            let key = match agent {
                Some(agent) => locator.locate_process(&whereabouts, agent).await?,
                None => locator.locate(&whereabouts).await?,
            };
            Some(Place {
                claim: Box::new(claims.claim(key.clone())),
                key,
            })
        })
    })
}

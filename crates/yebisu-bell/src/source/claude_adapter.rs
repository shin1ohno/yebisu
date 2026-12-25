//! Joins the listener to `yebisu_bell_core::agent::claude`, which understands
//! Claude Code's requests and writes its answers, and to the Herdr source,
//! which knows the terminals.

use super::{
    AgentKey,
    claude::{Adapter, Answering, Locate, Place, Question, Subagents},
    herdr::{Claim, Claims},
};
use crate::herdr::locate::{Locator, Whereabouts};
use std::{io::Read as _, path::Path, sync::Arc, time::Duration};
use tokio::{
    sync::watch,
    task::JoinSet,
    time::{Instant, sleep},
};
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
            let home = Home {
                locator,
                claims,
                whereabouts,
                agent,
            };
            let key = home.find().await?;
            let claim = home.claims.claim(key.clone());
            let (names, moves) = watch::channel(key.clone());
            let mut following = JoinSet::new();
            following.spawn(home.follow(claim, names));
            Some(Place {
                key,
                claim: Box::new(following),
                moves: Some(moves),
            })
        })
    })
}

/// Between two tries to find a terminal again. A server that is replaced while
/// its agents go on is back after a moment.
const AGAIN: Duration = Duration::from_millis(200);
/// Then its server is gone for good, or the terminal is.
const LOST: Duration = Duration::from_secs(20);

/// Where the agent of a question said that it runs.
struct Home {
    locator: Locator,
    claims: Claims,
    whereabouts: Whereabouts,
    agent: Option<u32>,
}

impl Home {
    async fn find(&self) -> Option<AgentKey> {
        self.find_at(&self.whereabouts).await
    }

    async fn find_at(&self, whereabouts: &Whereabouts) -> Option<AgentKey> {
        match self.agent {
            Some(agent) => self.locator.locate_process(whereabouts, agent).await,
            None => self.locator.locate(whereabouts).await,
        }
    }

    /// Herdr remembers the first name of a pane that was moved, but not when it
    /// is replaced itself. Its last name goes on then.
    async fn find_after(&self, last: &AgentKey) -> Option<AgentKey> {
        if let Some(key) = self.find().await {
            return Some(key);
        }
        let AgentKey::Herdr { pane, .. } = last else {
            return None;
        };
        let whereabouts = Whereabouts {
            herdr_pane: Some(pane.clone()),
            ..self.whereabouts.clone()
        };
        self.find_at(&whereabouts).await
    }

    /// Keeps the claim on the terminal while its name changes: a pane that is
    /// moved gets another one, and all do when their server is replaced. The
    /// name that the agent was started with still leads there. Without this the
    /// same dialog would be told a second time, as an unknown one.
    async fn follow(self, mut claim: Claim, names: watch::Sender<AgentKey>) {
        let mut servers = self.locator.directory().subscribe();
        // A server that was found just now may not be listed yet.
        let mut listed = false;
        loop {
            servers.borrow_and_update();
            if listed && !self.is_listed(&claim) {
                let searching = self.claims.search();
                if let Some(key) = self.find_again(claim.key()).await {
                    claim = self.claims.claim(key.clone());
                    names.send_replace(key);
                }
                drop(searching);
            }
            // Once lost, it is looked for whenever a server says something new.
            listed |= self.is_listed(&claim);
            if servers.changed().await.is_err() {
                return;
            }
        }
    }

    fn is_listed(&self, claim: &Claim) -> bool {
        self.locator.directory().agent(claim.key()).is_some()
    }

    /// The new name, or nothing when the terminal is back under its old one or
    /// is not found any more.
    async fn find_again(&self, old: &AgentKey) -> Option<AgentKey> {
        let until = Instant::now() + LOST;
        while Instant::now() < until {
            match self.find_after(old).await {
                Some(key) if key != *old => return Some(key),
                _ if self.locator.directory().agent(old).is_some() => return None,
                _ => sleep(AGAIN).await,
            }
        }
        None
    }
}

//! Typing into terminals for a person at the open app. Each terminal has a
//! worker of its own, which types its inputs in the order of the presses, so a
//! terminal that hangs holds up no other one.
//!
//! A press can build on the one before it: `down`, then `enter`. When one does
//! not arrive, everything pressed before the person could hear of it is refused
//! as well. Otherwise `enter` would confirm something they did not choose.

use super::{
    Input,
    post::Turn,
    terminal::{ANSWER_IN, TOO_MANY, TOO_SLOW, Terminals},
};
use crate::{
    Error, Result,
    source::{AgentKey, Right},
};
use std::{collections::HashMap, sync::Arc};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{Instant, timeout},
};
use yebisu_bell_core::text;

/// Inputs waiting for one terminal.
const WAITING: usize = 64;
/// Terminals with a worker. A person types into one or two at a time.
const TERMINALS: usize = 16;
const MAX_KEYS: usize = 64;
const MAX_KEY: usize = 32;
/// Bytes of one text, for the devices, the origin and the terminals alike.
pub(crate) const MAX_TEXT: usize = 4_096;
const NOT_PLAIN: Error = Error::Unsupported("this input is empty, too long or not plain");
const BEHIND_A_LOST_ONE: Error =
    Error::Unsupported("not typed, because an input before it did not arrive");

/// What a device gets that was removed here, or never had a right here.
pub(crate) const NO_RIGHT: Error = Error::Unsupported("this device may not type here");

/// One input, checked when it is typed: a refused one is a lost one.
struct Typed {
    input: Input,
    right: Right,
    turn: Turn,
    reply: oneshot::Sender<Result<()>>,
    _busy: Arc<()>,
}

struct Typist {
    inputs: mpsc::Sender<Typed>,
    /// Shared with every input that waits or is being typed.
    busy: Arc<()>,
    /// The last input that found no place in the queue.
    lost: Lost,
}

/// The workers of all terminals.
#[derive(Default)]
pub(super) struct Typing {
    typists: HashMap<AgentKey, Typist>,
}

impl Typing {
    /// Queues one input. New workers are started on `running`.
    pub(super) fn input(
        &mut self,
        terminals: &Arc<dyn Terminals>,
        running: &mut JoinSet<()>,
        agent: AgentKey,
        (input, right): (Input, Right),
        turn: Turn,
        reply: oneshot::Sender<Result<()>>,
    ) {
        let Some(typist) = self.typist(terminals, running, agent) else {
            let _ = reply.send(Err(TOO_MANY));
            return;
        };
        if typist.lost.covers(&turn) {
            let _ = reply.send(Err(BEHIND_A_LOST_ONE));
            return;
        }
        let typed = Typed {
            input,
            right,
            turn,
            reply,
            _busy: Arc::clone(&typist.busy),
        };
        if let Err(refused) = typist.inputs.try_send(typed) {
            typist.lost.one_now();
            let _ = refused.into_inner().reply.send(Err(TOO_MANY));
        }
    }

    /// The worker of `agent`; a new one when there is none, or when a panic has
    /// ended it. `None` when too many terminals are busy.
    fn typist(
        &mut self,
        terminals: &Arc<dyn Terminals>,
        running: &mut JoinSet<()>,
        agent: AgentKey,
    ) -> Option<&mut Typist> {
        self.typists.retain(|_, typist| !typist.inputs.is_closed());
        if !self.typists.contains_key(&agent) && self.typists.len() >= TERMINALS {
            // An idle worker ends when its queue is dropped.
            self.typists
                .retain(|_, typist| Arc::strong_count(&typist.busy) > 1);
            if self.typists.len() >= TERMINALS {
                return None;
            }
        }
        Some(self.typists.entry(agent.clone()).or_insert_with(|| {
            let (inputs, waiting) = mpsc::channel(WAITING);
            running.spawn(type_in_order(Arc::clone(terminals), agent, waiting));
            Typist {
                inputs,
                busy: Arc::default(),
                lost: Lost::default(),
            }
        }))
    }
}

/// When an input of one terminal was last lost.
#[derive(Default)]
struct Lost(Option<Instant>);

impl Lost {
    fn one_now(&mut self) {
        self.0 = Some(Instant::now());
    }

    /// Whether an input was pressed before the person could hear of the loss.
    fn covers(&self, turn: &Turn) -> bool {
        self.0.is_some_and(|lost| turn.posted() <= lost)
    }
}

async fn type_in_order(
    terminals: Arc<dyn Terminals>,
    agent: AgentKey,
    mut waiting: mpsc::Receiver<Typed>,
) {
    let mut lost = Lost::default();
    while let Some(next) = waiting.recv().await {
        if lost.covers(&next.turn) {
            let _ = next.reply.send(Err(BEHIND_A_LOST_ONE));
            continue;
        }
        // Nobody waits for it any more; typing it now would surprise.
        if !next.turn.take() {
            lost.one_now();
            continue;
        }
        let result = match next.input.fits() {
            true => act(&*terminals, agent.clone(), next.input, next.right).await,
            false => Err(NOT_PLAIN),
        };
        if result.is_err() {
            lost.one_now();
        }
        let _ = next.reply.send(result);
    }
}

/// Types one input. Whoever removes its device waits until it is over.
async fn act(terminals: &dyn Terminals, agent: AgentKey, input: Input, right: Right) -> Result<()> {
    let act = right.act().ok_or(NO_RIGHT)?;
    let Ok(result) = timeout(ANSWER_IN, terminals.input(agent, input, right)).await else {
        return Err(TOO_SLOW);
    };
    // A server that took it and did not say so may still be about to type.
    if !matches!(result, Err(Error::Herdr(_))) {
        act.over();
    }
    result
}

impl Input {
    /// Whether this may be typed. Text is text: a control character in it could
    /// end a paste early and turn the rest into commands, so those have names of
    /// their own among the keys. The hub asks before it uses up the number of a
    /// request, and each origin asks again.
    pub(crate) fn fits(&self) -> bool {
        match self {
            Self::Keys(keys) => {
                (1..=MAX_KEYS).contains(&keys.len())
                    && keys.iter().all(|key| {
                        (1..=MAX_KEY).contains(&key.len()) && key.chars().all(text::is_plain)
                    })
            }
            Self::Text(typed) => {
                let plain = |one| matches!(one, '\n' | '\t') || text::is_plain(one);
                (1..=MAX_TEXT).contains(&typed.len()) && typed.chars().all(plain)
            }
        }
    }
}

#[cfg(test)]
mod tests;

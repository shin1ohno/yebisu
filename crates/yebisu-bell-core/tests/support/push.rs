//! A phone that pushes go to, and cards and hosts of any size.

use super::{Random, Script, approval, choice, part, public, secret};
use yebisu_bell_core::{
    card::{
        Card, Draft, Effect, Kind, MAX_BODY, MAX_HEADER, MAX_LABEL, MAX_NAME, MAX_TEXT, MAX_TITLE,
    },
    fleet::{Agent, AgentState, Host},
    id::{Epoch, HostId, PushId},
    notice::{Activity, Alert, Push, Recipient, open_activity, open_alert},
    trust::{Level, PublicKey},
};

pub const NOW_MS: u64 = 1_798_104_297_500;
pub const PUSH: PushId = PushId::from_bytes([0xab; 16]);

/// A device to send to; `random` is fixed, which only a test may do.
pub struct Phone(PublicKey);

impl Phone {
    pub fn new() -> Self {
        Self(public("seal"))
    }

    pub fn to(&self, seq: u64) -> Recipient<'_> {
        Recipient {
            seal: &self.0,
            push: PUSH,
            seq,
            random: &[9; 44],
        }
    }
}

pub fn alert(push: &Push) -> Alert {
    open_alert(&secret("seal"), &push.body).unwrap()
}

pub fn activity(push: &Push) -> Activity {
    open_activity(&secret("seal"), &push.body).unwrap()
}

/// A card whose texts have lengths chosen by `length`, given each limit.
pub fn card(
    random: &mut Random,
    script: Script,
    kind: Kind,
    choices: &[usize],
    mut length: impl FnMut(&mut Random, usize) -> usize,
) -> Card {
    let mut text = |limit| {
        let length = length(random, limit);
        random.text(script, length)
    };
    let mut number = 0;
    let parts = choices.iter().map(|count| {
        let mut asked = part(Vec::new());
        asked.header = text(MAX_HEADER);
        asked.text = text(MAX_TEXT);
        for _ in 0..*count {
            number += 1;
            // A label may not be empty.
            let label = format!("{number}{}", text(MAX_LABEL - 2));
            let id = format!("c{number}");
            asked
                .choices
                .push(choice(&id, &label, Effect::Pick, Level::Locked));
        }
        asked
    });
    let parts = parts.collect();
    Draft {
        kind,
        parts,
        host_name: text(MAX_NAME),
        agent: text(MAX_NAME),
        place: text(MAX_NAME),
        title: text(MAX_TITLE),
        body: text(MAX_BODY),
        ..approval()
    }
    .finish()
    .unwrap()
}

pub fn hosts(count: usize, name: &str, states: &[AgentState]) -> Vec<Host> {
    let agents = |index: usize| {
        let agent = |state: &AgentState| Agent {
            id: format!("{index}"),
            name: "claude".to_owned(),
            place: "yebisu".to_owned(),
            state: *state,
            since_ms: 0,
            question: None,
            terminal: true,
        };
        states.iter().map(agent).collect()
    };
    let host = |index| Host {
        host: HostId::from_bytes([1; 32]),
        name: name.to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        reachable: index != 1,
        agents: agents(index),
    };
    (0..count).map(host).collect()
}

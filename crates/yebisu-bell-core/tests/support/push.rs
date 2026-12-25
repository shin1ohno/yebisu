//! A phone that pushes go to, and cards and hosts of any size.

use super::{Random, Script, approval, choice, part, public, secret};
use yebisu_bell_core::{
    card::{
        Card, Draft, Effect, Kind, MAX_BODY, MAX_HEADER, MAX_LABEL, MAX_NAME, MAX_TEXT, MAX_TITLE,
        Part,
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

/// The longest description of an option in [`questions`]: two sentences. A card
/// has no limit for it, because it only has to fit into the body.
const DESCRIPTION: usize = 240;

/// The body of an agent's own questions as the adapters write it: every option
/// by number, with its label and a description.
pub fn options(parts: &[Part], mut description: impl FnMut() -> String) -> String {
    let mut lines = Vec::new();
    for part in parts {
        if parts.len() > 1 && !part.header.is_empty() {
            lines.push(format!("【{}】", part.header));
        }
        for (index, choice) in part.choices.iter().enumerate() {
            let line = format!("{}. {}: {}", index + 1, choice.label, description());
            lines.push(line);
        }
    }
    lines.join("\n")
}

/// [`card`] for an agent's own questions, with [`options`] as its body.
pub fn questions(
    random: &mut Random,
    script: Script,
    choices: &[usize],
    mut length: impl FnMut(&mut Random, usize) -> usize,
) -> Card {
    let card = card(random, script, Kind::Choice, choices, &mut length);
    let body = options(&card.parts, || {
        let length = length(random, DESCRIPTION);
        random.text(script, length)
    });
    Draft {
        kind: card.kind,
        title: card.title,
        body,
        parts: card.parts,
        host_name: card.host_name,
        agent: card.agent,
        place: card.place,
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
            questions: Vec::new(),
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

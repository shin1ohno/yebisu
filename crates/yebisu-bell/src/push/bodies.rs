//! The glue between the planner and the pushes of `yebisu_bell_core::notice`.
//!
//! NOT IN THE MODULE TREE YET: that module comes with another branch. Once both
//! are together, add these lines to `push.rs`; the test beside this file then
//! runs too:
//!
//! ```text
//! mod bodies;
//! pub use bodies::Notices;
//! ```

use super::{ActivityStep, ActivityView, Addressed, PushBodies};
use crate::{
    Error, Result,
    apns::{Priority, Push, PushType},
};
use yebisu_bell_core::{
    card::Card,
    desk::Closed,
    id::HostId,
    notice::{self, Recipient, View},
    seal::RANDOM_LEN,
};

/// The pushes of the contract, sealed to each device.
#[derive(Clone, Copy, Debug)]
pub struct Notices {
    /// Names this hub in the attributes of a Live Activity.
    pub hub: HostId,
}

impl PushBodies for Notices {
    fn ask(&self, to: &Addressed<'_>, card: &Card) -> Result<Push> {
        sealed(to, |recipient| {
            notice::ask(recipient, card, to.open, to.now_ms)
        })
    }

    fn gone(&self, to: &Addressed<'_>, card: &Card, reason: Closed) -> Result<Push> {
        sealed(to, |recipient| {
            let about = Some(card);
            notice::gone(recipient, card.question, reason, about, to.open, to.now_ms)
        })
    }

    fn activity(
        &self,
        to: &Addressed<'_>,
        step: ActivityStep,
        view: &ActivityView,
        urgent: bool,
    ) -> Result<Push> {
        let view = View {
            card: view.card.as_deref(),
            hosts: view.fleet.hosts(),
            now_ms: to.now_ms,
        };
        sealed(to, |recipient| match step {
            ActivityStep::Start => notice::activity_start(recipient, &self.hub, &view),
            ActivityStep::Update => notice::activity_update(recipient, &view, urgent),
            // A time in the past takes it off the Lock Screen at once.
            ActivityStep::End => notice::activity_end(recipient, &view, 1),
        })
    }
}

fn sealed(
    to: &Addressed<'_>,
    build: impl FnOnce(&Recipient<'_>) -> yebisu_bell_core::Result<notice::Push>,
) -> Result<Push> {
    let mut random = [0; RANDOM_LEN];
    getrandom::fill(&mut random).map_err(|_| Error::Random)?;
    let push = build(&Recipient {
        seal: to.seal,
        push: to.push,
        seq: to.seq,
        random: &random,
    })?;
    Ok(Push {
        id: to.push,
        push_type: match push.push_type {
            notice::PushType::Alert => PushType::Alert,
            notice::PushType::LiveActivity => PushType::LiveActivity,
        },
        priority: match push.priority {
            10 => Priority::Now,
            _ => Priority::WhenConvenient,
        },
        collapse_id: push.collapse_id,
        expires_s: push.expiration_s.unwrap_or(0),
        body: push.body,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

//! A run's state for a person. Steps are named as the page names them
//! (`web::step`).
use crate::{machine::Machine, sim::Sim};

/// What a run has come to, one line per fact.
pub fn state<M: Machine>(sim: &Sim<M>) -> Vec<String> {
    let mut lines = vec![format!(
        "open {:?} cursor {:?} responder {} marked {:?} queue {:?}",
        sim.app
            .open
            .iter()
            .map(|open| open.surface.name())
            .collect::<Vec<_>>(),
        sim.app.cursor(),
        sim.uikit.responder,
        sim.uikit.marked,
        sim.uikit.queue,
    )];
    lines.push(
        sim.input
            .describe(&sim.app)
            .into_iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join(" | "),
    );
    lines
}

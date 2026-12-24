//! A colour for each machine (herdr-app issue 1224): a small mark on the
//! agents' second line, and on a tab whose terminals run on another machine.
//! With one machine there is nothing to tell apart and no mark.
use super::model::AgentLine;
use crate::{app::Smoke, core::other_machine, shell::style::color};
use gpui::{Div, div, prelude::*, px, rgb};
use std::collections::BTreeSet;

const WIDTH: f32 = 3.;
const HEIGHT: f32 = 10.;

/// The colours of `machines` in their order. A name keeps its colour whatever
/// the order of the hosts is; only a machine whose colour is taken by an
/// earlier name moves on to the next free one.
pub(super) fn inks(machines: &BTreeSet<String>) -> Vec<(&str, u32)> {
    let palette = color::MACHINES;
    let mut taken = vec![false; palette.len()];
    let mut inks = Vec::with_capacity(machines.len());
    for machine in machines {
        let start = machine.bytes().fold(7_usize, |sum, byte| {
            sum.wrapping_mul(31).wrapping_add(usize::from(byte))
        }) % palette.len();
        let free = (0..palette.len())
            .map(|step| (start + step) % palette.len())
            .find(|at| !taken[*at]);
        let at = free.unwrap_or(start);
        taken[at] = true;
        inks.push((machine.as_str(), palette[at]));
    }
    inks
}

pub(crate) fn draw(ink: u32, of: &str) -> Div {
    let id = format!("{of}-machine");
    div()
        .debug_selector(move || id)
        .flex_none()
        .w(px(WIDTH))
        .h(px(HEIGHT))
        .rounded_full()
        .bg(rgb(ink))
}

/// The machine of a terminal of `host`: its own, or the one the core added.
fn of(host: &str, address: &str) -> String {
    let (_, address) = crate::shell::herdr2_frame::session::split_pane_identity(address);
    other_machine(address)
        .map_or(host, |(machine, _)| machine)
        .to_owned()
}

impl Smoke {
    /// The machines of the saved and open hosts, and those their cores added.
    fn machines(&self) -> BTreeSet<String> {
        let mut machines = self.setup.hosts.iter().cloned().collect::<BTreeSet<_>>();
        for terminal in self.board.terminals(&self.terminal) {
            let host = &terminal.reconnect.target;
            if host.is_empty() {
                continue;
            }
            machines.insert(host.clone());
            let core = terminal.core.as_ref().filter(|_| terminal.core_mode);
            let listed = core.and_then(crate::core::Session::statuses);
            let listed = listed.iter().flatten().map(|status| &status.address);
            machines.extend(listed.map(|address| of(host, address)));
        }
        machines
    }

    /// `agents` with the colour of the machine each runs on.
    pub(super) fn with_machine_inks(&self, mut agents: Vec<AgentLine>) -> Vec<AgentLine> {
        let of = |line: &AgentLine| line.row.identity.clone();
        let of = agents.iter().map(of).collect::<Vec<_>>();
        let of = of.iter().map(|id| (id.host.as_str(), id.pane.as_str()));
        for (line, ink) in agents.iter_mut().zip(self.machine_inks(of)) {
            line.notes.machine = ink;
        }
        agents
    }

    /// The colour of each `(host, address)`; `None` with one machine only.
    fn machine_inks<'a>(
        &self,
        terminals: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> Vec<Option<u32>> {
        let machines = self.machines();
        let inks = inks(&machines);
        terminals
            .map(|(host, address)| {
                let machine = of(host, address);
                let ink = inks.iter().find(|(name, _)| *name == machine);
                ink.filter(|_| inks.len() > 1).map(|(_, ink)| *ink)
            })
            .collect()
    }

    /// The mark of a Herdr 2 tab that shows another machine's terminal.
    pub(in crate::shell) fn tab_machine_ink(&self, panes: &[String]) -> Option<u32> {
        let other = panes.iter().find(|pane| other_machine(pane).is_some())?;
        let host = self.terminal.reconnect.target.as_str();
        let inks = self.machine_inks([(host, other.as_str())].into_iter());
        inks.into_iter().next().flatten()
    }
}

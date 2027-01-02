//! Plain terminals of the machines a host's core added, `boss/t51`
//! (herdr-app#1702). Such a machine may be reached by a command only that
//! core can run (`hc machine add --via`), so it is never offered as an SSH
//! host: each of its terminals has a row under the host that reaches it, and a
//! tap opens it there, in the host's own session. Its agents are in AGENTS,
//! and a terminal that is open in a tab here has that tab instead of a row.
use super::{
    CoreStatus,
    session::split_pane_identity,
    sidebar::{CoreRow, Processes},
};
use crate::{
    app::Smoke,
    core::other_machine,
    host_text::excerpt,
    shell::{
        HerdrKind, filter,
        sidebar::{
            forward_row::{MIN_HEIGHT, PADDING_LEFT, PADDING_RIGHT},
            model::HostEntry,
        },
        sidebar_list::ListRow,
        style::{color, text},
        text_size::{TextPoints as _, line as line_height},
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};

/// Rows the sidebar shows under one host; the search lists every one.
const SHOWN: usize = 6;

/// The line below them that says how many more there are, at 100%.
const MORE_LINE: f32 = 19.;

/// How tall the row draws that line; none without more.
pub(crate) fn more_height(more: usize) -> f32 {
    if more > 0 {
        line_height(MORE_LINE).into()
    } else {
        0.
    }
}

/// A terminal of another machine, on the connection its row was drawn from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MachineTerminal {
    /// The saved host whose core reaches the machine.
    pub(crate) host: String,
    pub(crate) boot: String,
    pub(crate) generation: u64,
    /// The machine as that core calls it.
    pub(crate) machine: String,
    /// The pane identity a tap opens (`CoreRow::Agent`), session included.
    pub(crate) pane: String,
}

impl MachineTerminal {
    /// `boss/t51`: what `hc ls` on the host calls it.
    pub(crate) fn name(&self) -> String {
        excerpt(split_pane_identity(&self.pane).1.as_bytes())
    }

    pub(crate) fn matches(&self, query: &str) -> bool {
        filter::matches(query, &format!("{} {}", self.name(), self.host))
    }
}

/// `address`, listed without an agent, if another machine runs it.
pub(super) fn plain(
    entry: &HostEntry,
    pane: String,
    status: &CoreStatus,
) -> Option<MachineTerminal> {
    let (machine, _) = other_machine(&status.address)?;
    status.status.is_none().then(|| MachineTerminal {
        host: entry.host.clone(),
        boot: entry.boot.clone(),
        generation: entry.generation,
        machine: excerpt(machine.as_bytes()),
        pane,
    })
}

/// A machine that is connected here as a host of its own shows its terminals
/// there: the same address and process under another host.
pub(super) fn drop_relisted(hosts: &mut [HostEntry], processes: &Processes) {
    let process = |host: &str, pane: &str| {
        let (shown, pids) = processes.get(host)?;
        let (session, address) = split_pane_identity(pane);
        (session == shown).then(|| pids.get(address)).flatten()
    };
    for host in hosts {
        host.machine_terminals.retain(|terminal| {
            let own = other_machine(split_pane_identity(&terminal.pane).1)
                .zip(process(&terminal.host, &terminal.pane));
            !own.is_some_and(|((_, address), pid)| {
                processes.iter().any(|(owner, (_, pids))| {
                    *owner != terminal.host && pids.get(address) == Some(pid)
                })
            })
        });
    }
}

/// `rows` with each connected host's machine terminals after its spaces.
pub(crate) fn with_machines(rows: Vec<ListRow>, hosts: &[HostEntry]) -> Vec<ListRow> {
    let mut out = Vec::with_capacity(rows.len());
    let mut under: Option<String> = None;
    let finish = |under: &mut Option<String>, out: &mut Vec<ListRow>| {
        if let Some(host) = under.take() {
            let of_host = hosts
                .iter()
                .filter(|entry| entry.host == host && entry.kind == HerdrKind::Herdr2);
            out.extend(
                of_host
                    .flat_map(|entry| entry.machine_terminals.iter().cloned())
                    .map(ListRow::Machine),
            );
        }
    };
    for row in rows {
        if let ListRow::Host(host) = &row {
            finish(&mut under, &mut out);
            under = Some(host.name.destination().to_owned());
        }
        out.push(row);
    }
    finish(&mut under, &mut out);
    out
}

/// The rows the sidebar draws: [`SHOWN`] of a host, and how many more there
/// are after its last one.
pub(crate) fn bounded(rows: Vec<ListRow>) -> Vec<(ListRow, usize)> {
    let mut out: Vec<(ListRow, usize)> = Vec::with_capacity(rows.len());
    let mut of_host = 0;
    for row in rows {
        of_host = match &row {
            ListRow::Machine(_) => of_host + 1,
            _ => 0,
        };
        match out.last_mut() {
            Some((_, more)) if of_host > SHOWN => *more += 1,
            _ => out.push((row, 0)),
        }
    }
    out
}

impl Smoke {
    /// Opens the terminal in the session of the host that reaches it.
    pub(crate) fn open_machine_terminal(
        &mut self,
        row: &MachineTerminal,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let pane = CoreRow::Agent(row.pane.clone());
        self.open_herdr2_row(&row.host, &row.boot, row.generation, pane, cx)
    }

    /// Opens what a row of a Herdr 2 host names.
    pub(crate) fn tap_core_row(
        &mut self,
        host: &str,
        boot: &str,
        generation: u64,
        target: CoreRow,
        cx: &mut Context<Self>,
    ) {
        match self.open_herdr2_row(host, boot, generation, target, cx) {
            Ok(()) => self.close_list_over_terminal(),
            Err(error) => self.terminal.live.status = error.to_string(),
        }
        cx.notify();
    }

    pub(crate) fn machine_row(
        &self,
        row: &MachineTerminal,
        more: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host = self.setup.host_name(&row.host);
        let name = row.name();
        let id = format!("sidebar-machine-{}-{name}", row.host);
        let selector = id.clone();
        let target = row.clone();
        let line = div()
            .id(gpui::ElementId::Name(id.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("Open terminal {name} through {host}"))
            .flex()
            .flex_none()
            .items_center()
            .min_h(px(MIN_HEIGHT))
            .pl(px(PADDING_LEFT))
            .pr(px(PADDING_RIGHT))
            .text_points(text::BASE)
            .child(div().min_w_0().truncate().child(name))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.dismiss_virtual_keyboard();
                if let Err(error) = this.open_machine_terminal(&target, cx) {
                    this.terminal.live.status = error.to_string();
                }
                cx.notify();
            }));
        div()
            .flex_none()
            .child(line)
            .when(more > 0, |rows| {
                rows.child(
                    div()
                        .h(line_height(MORE_LINE))
                        .pl(px(PADDING_LEFT))
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(format!("{more} more in Search")),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "machine_rows_tests.rs"]
mod tests;

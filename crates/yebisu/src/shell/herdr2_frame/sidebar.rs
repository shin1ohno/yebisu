//! The Herdr 2 source and navigation for the shared sidebar.
use super::session;
use crate::{
    app::Smoke,
    core::{SessionInfo, other_machine},
    shell::{
        HerdrKind,
        sidebar::{
            SidebarState, display_name,
            model::{HostEntry, HostLink, host_link, order_hosts},
            terminals,
        },
    },
    terminal_view::TerminalView,
};
use gpui::Context;
use std::collections::BTreeMap;

/// The Herdr 2 spaces a view listed while it was connected, and the one it
/// served. The sidebar draws them, not connected, while the view has no
/// connected session: a host whose only session ended (a lost link, a
/// failed dial, Background, Detach) would otherwise lose every space,
/// `default` included, until a new space made a new session.
#[derive(Clone, Debug, Default)]
pub(crate) struct Listed {
    pub(crate) current: String,
    pub(crate) rows: Vec<SessionInfo>,
    /// The id of the core that served `current`.
    pub(crate) core_id: Option<String>,
    /// The process of each terminal that core listed last.
    pub(crate) pids: BTreeMap<String, i32>,
    /// Herdr 1: the boot ID of its last snapshot. It has no `rows`.
    pub(crate) boot: Option<String>,
    /// `Link::trust` of the connection that listed it.
    pub(crate) trust: Option<u64>,
}

impl Listed {
    /// The space was removed: it is not drawn again.
    pub(crate) fn forget(&mut self, name: &str) {
        self.rows.retain(|row| row.name != name);
    }

    /// Another core serves the space now: its row stays, without what the
    /// core before it had.
    pub(super) fn core_changed(&mut self, name: &str) {
        if self.current == name {
            self.core_id = None;
            self.pids.clear();
        }
        for row in self.rows.iter_mut().filter(|row| row.name == name) {
            row.core_id = None;
            row.doc = None;
            row.statuses.clear();
            row.tabs.clear();
        }
    }
}

impl TerminalView {
    /// Keeps the list of a connected session for `Listed`; called with each
    /// update the view takes.
    pub(crate) fn note_listed(&mut self) {
        if !self.live.connected {
            return;
        }
        if !self.core_mode {
            if let Some(snapshot) = crate::board::snapshot(&self.live) {
                self.listed.boot = Some(snapshot.boot_id.clone());
                self.listed.trust = self.link.trust;
            }
            return;
        }
        let Some(core) = &self.core else {
            return;
        };
        let rows = core.sessions(self.live.input_epoch);
        if !rows.is_empty() {
            let core_id = core.core_id();
            let mut pids = core.pids();
            if pids.is_empty()
                && self.listed.current == core.name()
                && self.listed.core_id == core_id
            {
                pids = std::mem::take(&mut self.listed.pids);
            }
            self.listed = Listed {
                current: core.name().to_owned(),
                rows,
                core_id,
                pids,
                boot: None,
                trust: self.link.trust,
            };
        }
    }
}

/// Herdr 2 host rows, before `same_host::Folds`: every Herdr 2 terminal view
/// (current and hidden)
/// whose session has a list, or that listed spaces before. A host with
/// neither has no row; one that is not connected keeps its row with the
/// spaces it listed last, each not connected.
pub(crate) fn herdr2_hosts(
    state: &SidebarState,
    current: &TerminalView,
    hidden: &BTreeMap<String, TerminalView>,
) -> Vec<HostEntry> {
    let target = current.reconnect.target.as_str();
    let mut processes = Processes::new();
    let mut views = Views::new();
    let mut hosts = hidden
        .iter()
        .map(|(host, terminal)| (host.as_str(), terminal))
        .chain(std::iter::once((target, current)))
        .filter(|(host, terminal)| !host.is_empty() && terminal.core_mode)
        .filter_map(|(host, terminal)| {
            let link = host_link(&terminal.live);
            let core = terminal.core.as_ref();
            let statuses = core.and_then(|core| {
                let offers = core.resume_offers();
                Some(crate::shell::resume_offer::with_ended(
                    core.statuses()?,
                    offers,
                ))
            });
            let catalog =
                core.map_or_else(Vec::new, |core| core.sessions(terminal.live.input_epoch));
            #[cfg(test)]
            let catalog = match core {
                Some(core) if catalog.is_empty() && statuses.is_some() => {
                    session::bootstrap_catalog(core.name(), statuses.as_deref().unwrap_or_default())
                }
                _ => catalog,
            };
            if link == HostLink::Connected {
                state.groups.settle_herdr2(host, &catalog);
            }
            let offline = link != HostLink::Connected && !terminal.listed.rows.is_empty();
            if catalog.is_empty() && !offline {
                return None;
            }
            let mut entry = HostEntry::new(host, HerdrKind::Herdr2, link);
            entry.selected = std::ptr::eq(terminal, current);
            entry.generation = terminal.link.generation;
            entry.boot = crate::board::snapshot(&terminal.live)
                .map_or_else(String::new, |snapshot| snapshot.boot_id.clone());
            let facts = core.map(crate::core::Session::facts).unwrap_or_default();
            let published = session::Published {
                current: core.map_or(terminal.listed.current.as_str(), |core| core.name()),
                catalog: &catalog,
                statuses: statuses.as_deref().unwrap_or_default(),
                facts: &facts,
            };
            let mut entry = session::describe(entry, published, &terminal.listed.rows, state);
            for space in &mut entry.spaces {
                space.current &= entry.selected;
            }
            if let Some(core) = core {
                processes.insert(host.to_owned(), (core.name().to_owned(), core.pids()));
                views.insert(host.to_owned(), (core.name().to_owned(), core.views()));
            }
            Some(entry)
        })
        .collect::<Vec<_>>();
    // A relisted row is matched against its own host's rows as listed: the
    // viewer rule may drop the twin there, and the relisted row goes too.
    let own = own_agents(&hosts, &processes);
    drop_viewers(&mut hosts, &views);
    drop_relisted_of(&mut hosts, &processes, &own);
    drop_relisted_terminals(&mut hosts, &processes);
    super::machine_rows::drop_relisted(&mut hosts, &processes);
    order_hosts(&mut hosts, &state.host_order);
    hosts
}

/// Each host's shown session, and the process of every terminal it listed.
pub(super) type Processes = BTreeMap<String, (String, BTreeMap<String, i32>)>;

/// The terminal address and process of an agent of its host's shown session.
fn process<'a>(processes: &Processes, host: &str, pane: &'a str) -> Option<(&'a str, i32)> {
    let (shown, pids) = processes.get(host)?;
    let (session, address) = session::split_pane_identity(pane);
    (session == shown)
        .then(|| pids.get(address))
        .flatten()
        .map(|pid| (address, *pid))
}

/// An agent of a host's own machine: host, address and process.
type OwnAgent = (String, String, i32);

fn own_agents(hosts: &[HostEntry], processes: &Processes) -> Vec<OwnAgent> {
    hosts
        .iter()
        .flat_map(|host| {
            host.agents.iter().filter_map(|line| {
                let (address, pid) = process(processes, &host.host, &line.row.identity.pane)?;
                other_machine(address)
                    .is_none()
                    .then(|| (host.host.clone(), address.to_owned(), pid))
            })
        })
        .collect()
}

/// `drop_relisted_of` against the rows `hosts` holds now.
#[cfg(test)]
pub(super) fn drop_relisted(hosts: &mut [HostEntry], processes: &Processes) {
    let own = own_agents(hosts, processes);
    drop_relisted_of(hosts, processes, &own);
}

/// A core lists the agents of the machines it added, so an agent of a
/// machine that is a connected host here too would have two rows. Only its
/// own host's stays. The same terminal has the same address on its machine
/// and the same process; an agent without a known process keeps its row, and
/// so does one open in a tab of this host. `own` holds each host's own
/// agents as listed, before any other rule dropped one.
fn drop_relisted_of(hosts: &mut [HostEntry], processes: &Processes, own: &[OwnAgent]) {
    for host in hosts {
        let listed = host.agents.len();
        host.agents.retain(|line| {
            let relisted = || {
                let (address, pid) = process(processes, &host.host, &line.row.identity.pane)?;
                let (_, terminal) = other_machine(address)?;
                own.iter()
                    .find(|(owner, a, p)| *owner != host.host && a == terminal && *p == pid)
            };
            line.in_tab() || relisted().is_none()
        });
        if host.agents.len() < listed {
            rename(host);
        }
    }
}

/// The same for all terminals: search finds one of a connected host there,
/// and not a second time among the ones another host relists.
pub(super) fn drop_relisted_terminals(hosts: &mut [HostEntry], processes: &Processes) {
    let own = hosts
        .iter()
        .flat_map(|host| {
            host.terminals.iter().filter_map(|terminal| {
                let (address, pid) = process(processes, &host.host, &terminal.pane)?;
                other_machine(address)
                    .is_none()
                    .then(|| (host.host.clone(), address.to_owned(), pid))
            })
        })
        .collect::<Vec<OwnAgent>>();
    for host in hosts {
        host.terminals.retain(|terminal| {
            let relisted = || {
                let (address, pid) = process(processes, &host.host, &terminal.pane)?;
                let (_, address) = other_machine(address)?;
                own.iter()
                    .find(|(owner, a, p)| *owner != host.host && a == address && *p == pid)
            };
            terminal.tab > 0 || relisted().is_none()
        });
    }
}

/// A name that only a dropped row shared needs no suffix.
fn rename(host: &mut HostEntry) {
    let rows = host.agents.iter().map(|line| line.row.clone());
    let rows = rows.collect::<Vec<_>>();
    for line in &mut host.agents {
        line.shown = display_name(&line.row, &rows);
    }
}

/// Each host's shown session, and the terminal each viewer of it shows.
pub(super) type Views = BTreeMap<String, (String, BTreeMap<String, String>)>;

/// A terminal that runs `hc attach X` shows agent X's status as its own, so
/// one agent would have two rows. When the viewer and X are both agents of
/// a host's shown session, one row stays: the one in a tab, else X's own.
/// A view whose X is not such an agent drops nothing, and a host's views
/// never touch another host's rows.
pub(super) fn drop_viewers(hosts: &mut [HostEntry], views: &Views) {
    for host in hosts {
        let Some((shown, shows)) = views.get(&host.host) else {
            continue;
        };
        let in_tab = host
            .agents
            .iter()
            .filter_map(|line| {
                let (session, address) = session::split_pane_identity(&line.row.identity.pane);
                (session == shown).then(|| (address.to_owned(), line.in_tab()))
            })
            .collect::<BTreeMap<_, _>>();
        let dropped = shows
            .iter()
            .filter_map(|(viewer, target)| {
                let viewer_tab = *in_tab.get(viewer)?;
                let target_tab = *in_tab.get(target)?;
                let gone = if viewer_tab && !target_tab {
                    target
                } else {
                    viewer
                };
                Some((viewer.as_str(), target.as_str(), gone.as_str()))
            })
            .collect::<Vec<_>>();
        if dropped.is_empty() {
            continue;
        }
        tracing::debug!(host = %host.host, ?dropped, "agents: one row per viewed agent");
        // The helpers of the agent whose row goes nest under the row that stays.
        for terminal in &mut host.terminals {
            let Some(parent) = &terminal.parent else {
                continue;
            };
            let (session, address) = session::split_pane_identity(parent);
            if session == shown
                && let Some((viewer, target, gone)) =
                    dropped.iter().find(|(_, _, gone)| *gone == address)
            {
                let stays = if gone == viewer { target } else { viewer };
                terminal.parent = Some(session::pane_identity(session, stays));
            }
        }
        host.agents.retain(|line| {
            let (session, address) = session::split_pane_identity(&line.row.identity.pane);
            session != shown || !dropped.iter().any(|(_, _, gone)| *gone == address)
        });
        rename(host);
    }
}

#[derive(Clone)]
pub(crate) enum CoreRow {
    Space(String),
    Agent(String),
}

impl Smoke {
    /// Route a Herdr 2 row from its drawn host and connection generation.
    pub(crate) fn open_herdr2_row(
        &mut self,
        host: &str,
        boot: &str,
        generation: u64,
        target: CoreRow,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        self.route_herdr2_row(host, boot, generation, target, cx)?;
        // The same host stays selected and no navigation starts, so the
        // compact sidebar cannot tell that the row opened something.
        self.close_list_over_terminal();
        Ok(())
    }

    fn route_herdr2_row(
        &mut self,
        host: &str,
        boot: &str,
        generation: u64,
        target: CoreRow,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        if self.input_modal() {
            return Err(crate::Error::Ssh("Close the sheet first".into()));
        }
        if let CoreRow::Space(identity) = &target
            && let Some(view) = self.terminal_for(host, HerdrKind::Herdr2)
            && view.core_mode
            && !view.live.connected
            && view.link.generation == generation
        {
            return self.open_listed_space(host, identity, cx);
        }
        let view = self
            .terminal_for(host, HerdrKind::Herdr2)
            .filter(|view| {
                view.core_mode
                    && view.live.connected
                    && view.link.generation == generation
                    && crate::board::snapshot(&view.live)
                        .map_or("", |snapshot| snapshot.boot_id.as_str())
                        == boot
            })
            .ok_or_else(|| crate::Error::Ssh("Stale Herdr 2 row; tap again".into()))?;
        let core = view
            .core
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Stale Herdr 2 row; tap again".into()))?;
        let (session, address, space) = match &target {
            CoreRow::Space(identity) => {
                let (session, space) = session::split_space_identity(identity);
                (session, None, space)
            }
            CoreRow::Agent(identity) => {
                let (session, address) = session::split_pane_identity(identity);
                (session, Some(address), None)
            }
        };
        // #144 D2: a document space row draws that space; the plain
        // `default` row of a host reading the document draws the iPad-only
        // tabs (owner answer D2-1).
        let documented = core
            .sessions(view.live.input_epoch)
            .iter()
            .any(|row| row.name == super::HERDR2_SESSION && row.doc.is_some());
        let select_space = (address.is_none()
            && session == super::HERDR2_SESSION
            && (space.is_some() || documented))
            .then(|| crate::core::Command::SelectDocSpace(space.map(str::to_owned)));
        // A helper that is in no tab is looked at first: opening it would save
        // a tab for it and give it this iPad's size.
        let helper = session == core.name()
            && address.is_some_and(|address| {
                let facts = core.facts();
                let started = facts
                    .get(session)
                    .and_then(|facts| facts.get(address))
                    .is_some_and(|fact| fact.parent.is_some());
                let sessions = core.sessions(view.live.input_epoch);
                started
                    && sessions
                        .iter()
                        .find(|row| row.name == session)
                        .is_some_and(|row| !terminals::places(row).contains_key(address))
            });
        if session == core.name() {
            self.select_host_kind(host, HerdrKind::Herdr2);
            self.shell.sidebar.reveal_host(host);
            if let Some(address) = address.filter(|_| helper) {
                self.peek_soon(address);
                return Ok(());
            }
            if let Some(address) = address {
                self.try_core_command(crate::core::Command::FocusAddress(address.to_owned()))?;
            }
            if let Some(command) = select_space {
                self.try_core_command(command)?;
            }
            return Ok(());
        }
        let expected_core_id = {
            let sessions = core.sessions(view.live.input_epoch);
            let row = sessions.iter().find(|row| row.name == session);
            let Some(row) = row else {
                return Err(crate::Error::Ssh("Stale Herdr 2 session; tap again".into()));
            };
            if !row.confirmed {
                return Err(crate::Error::Ssh("Herdr 2 session is unconfirmed".into()));
            }
            if let Some(address) = address
                && !row.statuses.iter().any(|status| status.address == address)
            {
                return Err(crate::Error::Ssh("Stale Herdr 2 agent; tap again".into()));
            }
            row.core_id.clone()
        };
        self.connect_core_target(
            crate::core::SessionTarget {
                host: host.to_owned(),
                name: session.to_owned(),
                focus: address.map(str::to_owned),
                expected_core_id,
                initial_doc_selection: None,
            },
            cx,
        )?;
        // The new session's queue takes commands before its worker starts.
        match select_space {
            Some(command) => self.try_core_command(command),
            None => Ok(()),
        }
    }

    /// A space row drawn while its host had no connected session (`Listed`):
    /// the tap dials that space, as its row's Reconnect would.
    fn open_listed_space(
        &mut self,
        host: &str,
        identity: &str,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let (row, initial_doc_selection) = self
            .terminal_for(host, HerdrKind::Herdr2)
            .and_then(|view| session::offline_target(identity, &view.listed.rows))
            .ok_or_else(|| crate::Error::Ssh("Stale Herdr 2 row; tap again".into()))?;
        let target = crate::core::SessionTarget {
            host: host.to_owned(),
            name: row.name.clone(),
            focus: None,
            expected_core_id: row.core_id.clone(),
            initial_doc_selection,
        };
        self.shell.sidebar.reveal_host(host);
        self.connect_core_target(target, cx)?;
        self.terminal.kept_row_dial = true;
        Ok(())
    }
}

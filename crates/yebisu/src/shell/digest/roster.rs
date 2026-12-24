//! Every agent, space and host the app knows, read once a frame: the
//! sidebar's own rows with the agent's words, its folder and the list a lost
//! host gave last.
use super::ledger::{Ledger, Link, Sight, Unix, print};
use crate::{
    app::Smoke,
    board::snapshot,
    core::{DocRows, SessionInfo},
    shell::{
        HerdrKind,
        herdr2_frame::{
            CoreStatus, HERDR2_SESSION,
            session::{split_pane_identity, split_space_identity},
            sidebar::herdr2_hosts,
        },
        sidebar::{
            AgentIdentity, AgentRow,
            agent_icon::AgentIcon,
            model::{AgentLine, CAPTION_LIMIT, HostLink, order_hosts},
            view::host_entries,
        },
        sidebar_list::sources,
        sidebar_status::SidebarStatus,
    },
    terminal_view::TerminalView,
};
use sheprd_client::text::safe_text;
use std::collections::BTreeMap;

/// The longest message kept of a status report.
const WORDS: usize = 240;
const FOLDER: usize = 160;

/// One agent, live or as its lost host last listed it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Member {
    pub(crate) line: AgentLine,
    /// The connection the row was drawn from (`HostEntry`).
    pub(crate) boot: String,
    pub(crate) generation: u64,
    pub(crate) folder: String,
    /// The words of its status report.
    pub(crate) said: String,
    pub(crate) seq: u64,
    /// When it was last known; `None` while its host is live.
    pub(crate) lost: Option<Unix>,
}

/// One connection of a host.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RosterHost {
    pub(crate) host: String,
    pub(crate) kind: HerdrKind,
    pub(crate) link: HostLink,
    /// Connected, and its agents were listed: they are current.
    pub(crate) live: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RosterSpace {
    pub(crate) host: String,
    pub(crate) kind: HerdrKind,
    pub(crate) boot: String,
    pub(crate) generation: u64,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) status: SidebarStatus,
    /// Its host is not connected; opening it dials.
    pub(crate) lost: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Roster {
    /// In the saved Hosts order.
    pub(crate) hosts: Vec<RosterHost>,
    pub(crate) spaces: Vec<RosterSpace>,
    /// In the order of AGENTS; those of lost hosts keep their place.
    pub(crate) members: Vec<Member>,
}

impl RosterHost {
    pub(crate) fn key(&self) -> Link {
        (self.host.clone(), self.kind)
    }
}

impl Member {
    pub(crate) fn id(&self) -> &AgentIdentity {
        &self.line.row.identity
    }

    fn sight(&self) -> Sight {
        let row = &self.line.row;
        Sight {
            pane: row.identity.pane.clone(),
            name: self.line.shown.clone(),
            space: self.line.space.clone(),
            app: row.icon.label().to_owned(),
            status: row.status,
            boot: match row.identity.kind {
                HerdrKind::Herdr1 => self.boot.clone(),
                HerdrKind::Herdr2 => String::new(),
            },
            seq: self.seq,
            said: print(&self.said),
        }
    }
}

impl Roster {
    /// The agents of `link` as the ledger takes them.
    pub(crate) fn sights(&self, link: &Link) -> Vec<Sight> {
        self.members
            .iter()
            .filter(|member| member.lost.is_none() && belongs(member, link))
            .map(Member::sight)
            .collect()
    }

    pub(crate) fn member(&self, id: &AgentIdentity) -> Option<&Member> {
        self.members.iter().find(|member| member.id() == id)
    }
}

pub(crate) fn belongs(member: &Member, (host, kind): &Link) -> bool {
    let id = member.id();
    id.host == *host && id.kind == *kind
}

/// What a host says of one agent beside its row.
#[derive(Default)]
struct Facts {
    said: String,
    seq: u64,
}

fn words(status: &CoreStatus) -> String {
    let said = status.status.as_ref().map_or("", |status| &status.msg);
    let line = said.split_whitespace().collect::<Vec<_>>().join(" ");
    safe_text(&line, WORDS)
}

fn herdr1_facts(view: &TerminalView, pane: &str) -> Facts {
    let agent =
        snapshot(&view.live).and_then(|shown| shown.agents.iter().find(|a| a.pane_id == pane));
    let Some(agent) = agent else {
        return Facts::default();
    };
    use sheprd_client::protocol::AgentStatus as S;
    let state = match agent.agent_status {
        S::Blocked => "blocked",
        S::Working => "working",
        S::Done => "done",
        S::Idle => "idle",
        S::Unknown => "unknown",
    };
    let label = agent.state_labels.iter().find(|(name, _)| name == state);
    Facts {
        said: label.map_or_else(String::new, |(_, text)| safe_text(text, WORDS)),
        seq: agent.state_change_seq,
    }
}

/// The folder of a space row (`SpaceEntry::id`).
fn folder(view: &TerminalView, sessions: &[SessionInfo], space: &str) -> String {
    if !view.core_mode {
        let shown = snapshot(&view.live);
        let found = shown.and_then(|s| s.workspaces.iter().find(|w| w.workspace_id == space));
        return found.map_or_else(String::new, |w| safe_text(&w.new_workspace_cwd, FOLDER));
    }
    let (HERDR2_SESSION, Some(id)) = split_space_identity(space) else {
        return String::new();
    };
    let docs = sessions
        .iter()
        .find(|session| session.name == HERDR2_SESSION)
        .and_then(|session| session.doc.as_ref());
    match docs.map(|doc| &doc.state) {
        Some(DocRows::Readable(spaces)) => spaces
            .iter()
            .find(|space| space.id == id)
            .map_or_else(String::new, |space| safe_text(&space.folder, FOLDER)),
        _ => String::new(),
    }
}

/// A line of the ledger, for a host not reached since this launch.
fn remembered(ledger: &Ledger, link: &Link, at: Unix) -> Vec<Member> {
    let (host, kind) = link;
    ledger
        .entries
        .iter()
        .filter(|(id, _)| id.host == *host && id.kind == *kind)
        .map(|(id, entry)| Member {
            line: AgentLine {
                row: AgentRow {
                    identity: id.clone(),
                    name: entry.sight.name.clone(),
                    tab: 0,
                    status: entry.sight.status,
                    received: 0,
                    icon: AgentIcon::from_identity(Some(&entry.sight.app)),
                },
                shown: entry.sight.name.clone(),
                space: entry.sight.space.clone(),
                space_id: None,
            },
            boot: String::new(),
            generation: 0,
            folder: String::new(),
            said: String::new(),
            seq: 0,
            lost: Some(at),
        })
        .collect()
}

impl Smoke {
    /// Reads the roster. `known` holds what each connection listed last in
    /// this launch, the ledger what it listed before; both serve only while
    /// the connection is not live.
    pub(super) fn read_roster(&self) -> Roster {
        let state = &self.shell.sidebar;
        let views = self.board.hidden.iter().chain(&self.board.hidden_core);
        let mut entries = sources(
            host_entries(state, &self.terminal, views),
            herdr2_hosts(state, &self.terminal, &self.board.hidden_core),
        );
        let saved = if state.host_order.is_empty() {
            &self.setup.hosts
        } else {
            &state.host_order
        };
        order_hosts(&mut entries, saved);
        let mut roster = Roster::default();
        let mut found: BTreeMap<AgentIdentity, Member> = BTreeMap::new();
        for entry in &mut entries {
            let Some(view) = self.terminal_for(&entry.host, entry.kind) else {
                continue;
            };
            let core = view.core.as_ref().filter(|_| view.core_mode);
            let statuses = core.and_then(crate::core::Session::statuses);
            let sessions = core.map_or_else(Vec::new, |core| core.sessions(view.live.input_epoch));
            let live = entry.link == HostLink::Connected
                && match entry.kind {
                    HerdrKind::Herdr1 => snapshot(&view.live).is_some(),
                    HerdrKind::Herdr2 => statuses.is_some() && !sessions.is_empty(),
                };
            let host = RosterHost {
                host: entry.host.clone(),
                kind: entry.kind,
                link: entry.link,
                live,
            };
            for space in &entry.spaces {
                roster.spaces.push(RosterSpace {
                    host: entry.host.clone(),
                    kind: entry.kind,
                    boot: entry.boot.clone(),
                    generation: entry.generation,
                    id: space.id.clone(),
                    name: safe_text(&space.name, CAPTION_LIMIT),
                    folder: folder(view, &sessions, &space.id),
                    status: space.dot,
                    lost: entry.link != HostLink::Connected,
                });
            }
            let mut members = if live {
                let current = core.map_or("", |core| core.name());
                let facts = |pane: &str| {
                    if entry.kind == HerdrKind::Herdr1 {
                        return herdr1_facts(view, pane);
                    }
                    let (session, address) = split_pane_identity(pane);
                    let list = if session == current {
                        statuses.as_deref().unwrap_or_default()
                    } else {
                        let other = sessions.iter().find(|s| s.name == session);
                        other.map_or(&[][..], |s| s.statuses.as_slice())
                    };
                    let status = list.iter().find(|status| status.address == address);
                    Facts {
                        said: status.map(words).unwrap_or_default(),
                        seq: 0,
                    }
                };
                let member = |line: &AgentLine| {
                    let Facts { said, seq } = facts(&line.row.identity.pane);
                    let space = line.space_id.as_deref();
                    let mut line = line.clone();
                    line.shown = safe_text(&line.shown, CAPTION_LIMIT);
                    line.space = line.space.map(|name| safe_text(&name, CAPTION_LIMIT));
                    Member {
                        line,
                        boot: entry.boot.clone(),
                        generation: entry.generation,
                        folder: space.map_or_else(String::new, |id| folder(view, &sessions, id)),
                        said,
                        seq,
                        lost: None,
                    }
                };
                entry.agents.iter().map(member).collect()
            } else {
                self.lost_members(&host.key())
            };
            members.retain(|member| member.line.row.status.is_agent());
            // The lines go through AGENTS' own order, lost ones included.
            entry.agents = members.iter().map(|member| member.line.clone()).collect();
            found.extend(members.into_iter().map(|m| (m.id().clone(), m)));
            roster.hosts.push(host);
        }
        roster.members = state
            .ordered_agents(&entries)
            .iter()
            .filter_map(|line| found.remove(&line.row.identity))
            .collect();
        roster
    }

    /// What `link` listed last, with the time it was last live.
    fn lost_members(&self, link: &Link) -> Vec<Member> {
        let state = &self.shell.digest;
        let Some(at) = state.ledger.live.get(link).copied() else {
            return Vec::new();
        };
        match state.known.get(link) {
            Some(members) => members
                .iter()
                .map(|member| Member {
                    lost: Some(at),
                    ..member.clone()
                })
                .collect(),
            None => remembered(&state.ledger, link, at),
        }
    }
}

#[cfg(test)]
#[path = "roster_tests.rs"]
mod checks;

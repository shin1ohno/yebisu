//! A space made with "+" while the space on screen is in a group joins that
//! group (#1136). Only the very space the "+" made does: Herdr 1 names it in
//! the answer to the request, and Herdr 2's worker by the command's ticket.
//! When neither can be told, the space stays outside every group.
use super::identity;
use crate::{
    app::Smoke,
    board::snapshot,
    shell::{HerdrKind, herdr2_frame::HERDR2_SESSION},
    terminal_view::TerminalView,
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// How long the space may take to be listed and still join.
const JOIN_WAIT: Duration = Duration::from_secs(30);

/// What names the space.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Receipt {
    /// Herdr 1's request; `None` until it was sent.
    Request(Option<String>),
    Ticket(u64),
}

#[derive(Debug)]
pub(in crate::shell) struct Joining {
    host: String,
    boot: String,
    group: u64,
    receipt: Receipt,
    pub(super) until: Instant,
}

/// The space a `workspace.create` answer names.
pub(crate) fn created_space(response: &Value) -> Option<String> {
    let result = &response["result"];
    let id = result["workspace"]["workspace_id"].as_str()?;
    let usable = !id.is_empty() && id.len() <= identity::MAX_TEXT;
    (usable && result["type"] == "workspace_created").then(|| id.to_owned())
}

impl Receipt {
    fn kind(&self) -> HerdrKind {
        match self {
            Self::Request(_) => HerdrKind::Herdr1,
            Self::Ticket(_) => HerdrKind::Herdr2,
        }
    }

    /// The id of the space it made, once `view` knows it.
    fn made(&self, view: &TerminalView) -> Option<String> {
        match self {
            Self::Request(request) => {
                let (answered, id) = view.live.created_space.as_ref()?;
                (request.as_ref() == Some(answered)).then(|| id.clone())
            }
            Self::Ticket(ticket) => {
                let sessions = view.core.as_ref()?.sessions(view.live.input_epoch);
                let document = sessions.into_iter().find_map(|session| session.doc)?;
                let (made, id) = document.made?;
                (made == *ticket).then(|| format!("{HERDR2_SESSION}\0{id}"))
            }
        }
    }
}

fn boot(view: &TerminalView) -> &str {
    snapshot(&view.live).map_or("", |shown| shown.boot_id.as_str())
}

impl Smoke {
    /// A number for the next "+", never used twice in a run.
    pub(in crate::shell) fn next_space_ticket(&mut self) -> u64 {
        let groups = &mut self.shell.sidebar.groups;
        groups.tickets += 1;
        groups.tickets
    }

    /// The group the space of a "+" for `host` goes to: the one of the space
    /// on screen there. Read before the "+" runs, which may change it.
    pub(in crate::shell) fn group_of_new_space(
        &self,
        host: &str,
        kind: HerdrKind,
        ticket: u64,
    ) -> Option<Joining> {
        let view = &self.terminal;
        // While another command waits, Herdr 1 refuses the "+".
        if view.reconnect.target != host
            || view.herdr_kind() != kind
            || !view.live.connected
            || view.navigating.is_some()
        {
            return None;
        }
        let shown = identity::shown_space(view)?;
        let spaces = identity::spaces(view);
        let member = spaces.iter().find(|space| space.id == shown)?;
        let book = self.shell.sidebar.groups.book.borrow();
        let mut groups = book.groups(host).iter();
        let group = groups.find(|group| group.members.iter().any(|m| m.same_space(member)))?;
        Some(Joining {
            host: host.to_owned(),
            boot: boot(view).to_owned(),
            group: group.id,
            receipt: match kind {
                HerdrKind::Herdr1 => Receipt::Request(None),
                HerdrKind::Herdr2 => Receipt::Ticket(ticket),
            },
            until: Instant::now() + JOIN_WAIT,
        })
    }

    /// The "+" ran: waits for its space, unless nothing was asked for.
    pub(in crate::shell) fn await_new_space(&mut self, joining: Option<Joining>) {
        self.shell.sidebar.groups.joining = joining.and_then(|mut joining| {
            if let Receipt::Request(request) = &mut joining.receipt {
                *request = Some(self.terminal.navigating.as_ref()?.request.clone());
            }
            Some(joining)
        });
    }

    /// Puts the awaited space in its group once its host lists it.
    pub(super) fn join_new_space(&mut self) {
        let Some(joining) = &self.shell.sidebar.groups.joining else {
            return;
        };
        let view = self
            .terminal_for(&joining.host, joining.receipt.kind())
            .filter(|view| boot(view) == joining.boot && Instant::now() < joining.until);
        let member = match view {
            None => None,
            Some(view) => {
                let made = joining.receipt.made(view);
                let listed = made.and_then(|id| {
                    let mut spaces = identity::spaces(view).into_iter();
                    spaces.find(|space| space.id == id)
                });
                if listed.is_none() {
                    return;
                }
                listed
            }
        };
        let groups = &mut self.shell.sidebar.groups;
        if let Some(joining) = groups.joining.take()
            && let Some(member) = member
        {
            // The group may be gone or full by now: the space stays outside.
            let book = groups.book.get_mut();
            let _ = book.move_to(&joining.host, joining.group, member);
        }
    }
}

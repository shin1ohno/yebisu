//! Going through the sidebar with a hardware keyboard (Shift-Command-L, and
//! Herdr's prefix w; herdr-app issue 1824). The row the keys are on has a border of
//! its own, apart from the current space's mark. Return opens it, Escape
//! leaves; any other key leaves too and goes where it always goes.
use super::{AgentIdentity, model::HostEntry, view::SidebarTap};
use crate::{
    Error, Result,
    app::Smoke,
    settings::sidebar_view::SidebarView,
    shell::{
        HerdrKind,
        herdr2_frame::{
            machine_rows::{MachineTerminal, bounded},
            sidebar::CoreRow,
        },
        sidebar_list::{ListRow, ListSpace},
        style::{color, metric},
    },
};
use gpui::{Context, IntoElement, Keystroke, div, prelude::*, px, rgb};

/// A row the keys can be on, as it is drawn.
enum Stop {
    Space(ListSpace),
    Machine(MachineTerminal),
    Agent(AgentIdentity),
}

/// The row the keys are on, by what it is: its parts joined could be read as
/// another row's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) enum At {
    Space {
        host: String,
        kind: HerdrKind,
        id: String,
    },
    /// A plain terminal of another machine, by its host and pane.
    Machine(String, String),
    Agent(AgentIdentity),
}

impl At {
    pub(in crate::shell) fn machine(row: &MachineTerminal) -> Self {
        Self::Machine(row.host.clone(), row.pane.clone())
    }

    /// The name of its element.
    pub(super) fn id(&self) -> String {
        match self {
            Self::Space { host, kind, id } => {
                let prefix = match kind {
                    HerdrKind::Herdr1 => "sidebar-space",
                    HerdrKind::Herdr2 => "sidebar-core-space",
                };
                format!("{prefix}-{host}-{id}")
            }
            Self::Machine(host, pane) => {
                format!("sidebar-machine-{host}-{}", pane.escape_default())
            }
            Self::Agent(id) => {
                let prefix = match id.kind {
                    HerdrKind::Herdr1 => "sidebar-agent",
                    HerdrKind::Herdr2 => "sidebar-core-agent",
                };
                format!("{prefix}-{}-{}", id.host, id.pane.escape_default())
            }
        }
    }
}

impl Stop {
    fn at(&self) -> At {
        match self {
            Self::Space(space) => At::Space {
                host: space.host.clone(),
                kind: space.kind,
                id: space.entry.id.clone(),
            },
            Self::Machine(row) => At::machine(row),
            Self::Agent(id) => At::Agent(id.clone()),
        }
    }
}

impl Smoke {
    /// Whether the list is on screen: in the sidebar, or in the drawer.
    pub(super) fn sidebar_list_drawn(&self) -> bool {
        if self.compact_active() {
            self.compact_sidebar_open()
        } else {
            self.inbox_drawer_open() || !self.chrome_state().sidebar_hidden
        }
    }

    /// The rows as the list draws them, top to bottom.
    fn stops(&mut self) -> (Vec<Stop>, Vec<HostEntry>) {
        let (agents, hosts) = self.agents_in_order(false);
        let agents = agents
            .into_iter()
            .map(|line| Stop::Agent(line.row.identity));
        if self.shell.sidebar.view == SidebarView::Inbox {
            return (agents.collect(), hosts);
        }
        let query = self.sidebar_filter().to_owned();
        let folded = self.shell.sidebar.hosts_folded && query.trim().is_empty();
        let rows = bounded(self.sidebar_rows(&query).rows).into_iter();
        let spaces = rows.filter_map(|(row, _)| match row {
            ListRow::Space(space) if !folded => Some(Stop::Space(space)),
            ListRow::Machine(row) if !folded => Some(Stop::Machine(row)),
            _ => None,
        });
        (spaces.chain(agents).collect(), hosts)
    }

    /// Starts on the current row, or leaves.
    pub(super) fn toggle_sidebar_cursor(&mut self) -> Result<()> {
        if self.shell.sidebar.cursor.take().is_some() {
            return Ok(());
        }
        if !self.sidebar_list_drawn() {
            return Err(Error::Settings("Open the sidebar first".into()));
        }
        let (stops, _) = self.stops();
        let current = stops.iter().find(|stop| match stop {
            Stop::Space(space) => space.entry.current,
            // One that is open has a tab instead of a row.
            Stop::Machine(_) => false,
            Stop::Agent(id) => self.agent_in_front(id),
        });
        let start = current.or(stops.first()).map(Stop::at);
        if start.is_none() {
            return Err(Error::Settings("The list is empty".into()));
        }
        self.shell.sidebar.cursor = start;
        // The list may have been scrolled since the keys were there last.
        self.shell.sidebar.followed = None;
        Ok(())
    }

    /// A key while the mode is on; true when it was the mode's.
    pub(crate) fn sidebar_cursor_key(
        &mut self,
        key: &Keystroke,
        held: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.shell.sidebar.cursor.clone() else {
            return false;
        };
        cx.notify();
        if !self.sidebar_list_drawn() {
            self.shell.sidebar.cursor = None;
            return false;
        }
        let ours = !self.actions.herdr_prefix
            && !crate::actions::command_priority_masked(&self.terminal, &self.actions);
        if ours && crate::actions::agents::is_sidebar_key(key) {
            // Its repeats belong to the press that began the mode.
            if !held {
                self.shell.sidebar.cursor = None;
            }
            return true;
        }
        let (stops, hosts) = self.stops();
        let index = stops.iter().position(|stop| stop.at() == at);
        let plain = !key.modifiers.modified();
        let (Some(index), true) = (index, plain) else {
            self.shell.sidebar.cursor = None;
            return false;
        };
        let next = match key.key.as_str() {
            "down" => (index + 1).min(stops.len() - 1),
            "up" => index.saturating_sub(1),
            "enter" => {
                self.shell.sidebar.cursor = None;
                if let Err(error) = self.open_stop(&stops[index], &hosts, cx) {
                    self.terminal.live.status = error.to_string();
                }
                return true;
            }
            other => {
                self.shell.sidebar.cursor = None;
                return other == "escape";
            }
        };
        self.shell.sidebar.cursor = Some(stops[next].at());
        true
    }

    fn open_stop(
        &mut self,
        stop: &Stop,
        hosts: &[HostEntry],
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match stop {
            Stop::Space(space) if space.kind == HerdrKind::Herdr1 => {
                self.sidebar_tap(space.tap())?;
            }
            Stop::Space(space) => {
                let row = CoreRow::Space(space.entry.id.clone());
                self.open_herdr2_row(&space.host, &space.boot, space.generation, row, cx)?;
            }
            Stop::Machine(row) => self.open_machine_terminal(row, cx)?,
            Stop::Agent(id) => {
                let mut entries = hosts.iter();
                let host = entries.find(|host| host.host == id.host && host.kind == id.kind);
                let host = host.ok_or_else(|| Error::Ssh("The agent's host is gone".into()))?;
                self.open_agent(id, &host.boot, host.generation, cx)?;
            }
        }
        self.close_list_over_terminal();
        Ok(())
    }

    /// Opens an agent as a tap on its row does.
    pub(super) fn open_agent(
        &mut self,
        id: &AgentIdentity,
        boot: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match id.kind {
            HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Agent {
                host: id.host.clone(),
                pane: id.pane.clone(),
                boot: boot.to_owned(),
                generation,
            }),
            HerdrKind::Herdr2 => {
                let row = CoreRow::Agent(id.pane.clone());
                self.open_herdr2_row(&id.host, boot, generation, row, cx)
            }
        }
    }

    /// A press anywhere, or text typed without a key press (the software
    /// keyboard), is not about the row: the terminal has its keys again.
    pub(crate) fn leave_sidebar_cursor(&mut self, cx: &mut Context<Self>) {
        if self.shell.sidebar.cursor.take().is_some() {
            cx.notify();
        }
    }

    /// The mode ends when its row is gone, with its host or by itself.
    pub(super) fn check_sidebar_cursor(&mut self) {
        if let Some(at) = self.shell.sidebar.cursor.clone()
            && !self.stops().0.iter().any(|stop| stop.at() == at)
        {
            self.shell.sidebar.cursor = None;
        }
    }

    /// The border over the row the keys are on, which stays in view.
    pub(in crate::shell) fn cursor_mark(
        &self,
        row: &At,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let on = self.shell.sidebar.cursor.as_ref() == Some(row);
        on.then(|| {
            div()
                .debug_selector(|| "sidebar-cursor".into())
                .absolute()
                .inset_0()
                .child(
                    div()
                        .size_full()
                        .border(px(metric::LINE))
                        .border_color(rgb(color::ACCENT)),
                )
                .child(Self::row_probe(
                    format!("{}{row:?}", super::section::CURSOR),
                    cx,
                ))
        })
    }
}

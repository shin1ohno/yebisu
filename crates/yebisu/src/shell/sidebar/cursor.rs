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
        herdr2_frame::sidebar::CoreRow,
        sidebar_list::{ListRow, ListSpace},
        style::{color, metric},
    },
};
use gpui::{Context, IntoElement, Keystroke, div, prelude::*, px, rgb};

/// A row the keys can be on.
enum Stop {
    Space(ListSpace),
    Agent(AgentIdentity),
}

pub(super) fn space_id(host: &str, kind: HerdrKind, space: &str) -> String {
    let prefix = match kind {
        HerdrKind::Herdr1 => "sidebar-space",
        HerdrKind::Herdr2 => "sidebar-core-space",
    };
    format!("{prefix}-{host}-{space}")
}

pub(super) fn agent_id(id: &AgentIdentity) -> String {
    let prefix = match id.kind {
        HerdrKind::Herdr1 => "sidebar-agent",
        HerdrKind::Herdr2 => "sidebar-core-agent",
    };
    format!("{prefix}-{}-{}", id.host, id.pane.escape_default())
}

impl Stop {
    fn id(&self) -> String {
        match self {
            Self::Space(space) => space_id(&space.host, space.kind, &space.entry.id),
            Self::Agent(id) => agent_id(id),
        }
    }
}

impl Smoke {
    /// The rows as the list draws them, top to bottom.
    fn stops(&mut self) -> (Vec<Stop>, Vec<HostEntry>) {
        let query = self.sidebar_filter().to_owned();
        let rows = self.sidebar_rows(&query);
        if self.shell.sidebar.view == SidebarView::Inbox {
            let agents = self.inbox_order(&rows.agents);
            return (agents.into_iter().map(Stop::Agent).collect(), rows.hosts);
        }
        let folded = self.shell.sidebar.hosts_folded && query.trim().is_empty();
        let spaces = rows.rows.into_iter().filter_map(|row| match row {
            ListRow::Space(space) if !folded => Some(Stop::Space(space)),
            _ => None,
        });
        let agents = self.drawn_lines(rows.families, &rows.hosts).into_iter();
        let agents = agents.map(|line| Stop::Agent(line.row.identity));
        (spaces.chain(agents).collect(), rows.hosts)
    }

    /// Starts on the current row, or leaves.
    pub(super) fn toggle_sidebar_cursor(&mut self) -> Result<()> {
        if self.shell.sidebar.cursor.take().is_some() {
            return Ok(());
        }
        let drawer = self.compact_panel_open() || self.inbox_drawer_open();
        if self.chrome_state().sidebar_hidden && !drawer {
            return Err(Error::Settings("Open the sidebar first".into()));
        }
        let (stops, _) = self.stops();
        let current = stops.iter().find(|stop| match stop {
            Stop::Space(space) => space.entry.current,
            Stop::Agent(id) => self.agent_in_front(id),
        });
        let start = current.or(stops.first()).map(Stop::id);
        if start.is_none() {
            return Err(Error::Settings("The list is empty".into()));
        }
        self.shell.sidebar.cursor = start;
        Ok(())
    }

    /// A key while the mode is on; true when it was the mode's.
    pub(crate) fn sidebar_cursor_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.shell.sidebar.cursor.clone() else {
            return false;
        };
        cx.notify();
        let (stops, hosts) = self.stops();
        let index = stops.iter().position(|stop| stop.id() == at);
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
        self.shell.sidebar.cursor = Some(stops[next].id());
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

    /// The mode ends when its row is gone, with its host or by itself.
    pub(super) fn check_sidebar_cursor(&mut self) {
        if let Some(at) = self.shell.sidebar.cursor.clone()
            && !self.stops().0.iter().any(|stop| stop.id() == at)
        {
            self.shell.sidebar.cursor = None;
        }
    }

    /// The border over the row the keys are on, which stays in view.
    pub(super) fn cursor_mark(
        &self,
        row: &str,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let on = self.shell.sidebar.cursor.as_deref() == Some(row);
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
                    format!("{}{row}", super::section::CURSOR),
                    cx,
                ))
        })
    }
}

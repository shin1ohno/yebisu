//! Draws the Hosts / Inbox switch, the Inbox's groups and the unread dots.
//! The rows are the sidebar's own agent rows (`sidebar/agent_row.rs`), so a tap,
//! a long press, a pin and a rename work in both views.
use super::tabs::{self, Entry, TabRow};
use crate::{
    app::Smoke,
    settings::sidebar_view::SidebarView,
    shell::{
        list_window::{ListView, ListWindow},
        rename::{RenameAnchor, RenameObject},
        sidebar::{
            AgentIdentity,
            icons::Icon,
            model::{AgentLine, HostEntry},
        },
        style::{color, metric, radius, text, tint, weight},
        text_size::{self, TextPoints as _},
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use yebisu_parity::inbox::{Group, Row};

pub(crate) const HOSTS: &str = "Hosts";
pub(crate) const INBOX: &str = "Inbox";
/// The most the count says; the rail and the switch have no room for more.
const MOST: usize = 99;

/// How an agent row differs from a plain one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowMark<'a> {
    /// It finished and nobody looked: the dot before its status dot.
    pub(crate) unread: bool,
    /// Its row in the Inbox, when that is the list being drawn.
    pub(crate) inbox: Option<&'a Row>,
    /// What came of an Esc just sent to it.
    pub(crate) says: Option<&'static str>,
}

impl RowMark<'_> {
    /// The second line: in the Inbox what the agent says comes first.
    pub(crate) fn detail(&self, place: String) -> String {
        match self.inbox.and_then(|row| row.detail.as_deref()) {
            Some(detail) => format!("{detail} · {place}"),
            None => place,
        }
    }

    /// The word at the row's end. The group's heading says it already in the
    /// Inbox, except which rows failed; a working row shows its progress.
    pub(crate) fn word(&self, status: &'static str) -> String {
        if let Some(says) = self.says {
            return says.to_owned();
        }
        match self.inbox {
            None => status.to_owned(),
            Some(row) => match (row.group, row.progress) {
                (Group::NeedsYou, _) => status.to_owned(),
                (Group::Working, Some(percent)) => format!("{percent}%"),
                _ => String::new(),
            },
        }
    }
}

/// The count as drawn; `None` when there is nothing to say.
pub(crate) fn count(unread: usize) -> Option<String> {
    match unread {
        0 => None,
        1..=MOST => Some(unread.to_string()),
        _ => Some(format!("{MOST}+")),
    }
}

/// The unread dot at `size`, placed by the caller.
pub(crate) fn dot(size: f32) -> gpui::Div {
    div()
        .absolute()
        .size(px(size))
        .rounded_full()
        .bg(rgb(color::UNREAD))
}

/// The dot of a sidebar row: in its left margin, so no text moves.
pub(crate) fn row_dot(row: &str, height: f32) -> AnyElement {
    let id = format!("{row}-unread");
    dot(metric::SMALL_DOT)
        .debug_selector(move || id)
        .left(px((metric::SIDE - metric::SMALL_DOT) / 2.))
        .top(px((height - metric::SMALL_DOT) / 2.))
        .into_any_element()
}

impl Smoke {
    /// Agents that finished and nobody looked at.
    pub(crate) fn inbox_unread(&self) -> usize {
        self.shell.inbox.model.unread()
    }

    /// How an AGENTS row differs from a plain one.
    pub(in crate::shell) fn agents_row_mark(&self, id: &AgentIdentity) -> RowMark<'_> {
        RowMark {
            unread: self.inbox_row(id).is_some_and(|row| row.unread),
            inbox: None,
            says: self.shell.inbox.escapes.says(id),
        }
    }

    /// The Hosts / Inbox switch, above the list in the sidebar column and in
    /// the compact drawer. It does not scroll with the list.
    pub(crate) fn render_sidebar_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.shell.sidebar.view;
        let count = count(self.inbox_unread());
        let option = |id: &'static str,
                      qa: Option<AnyElement>,
                      label: &'static str,
                      view: SidebarView,
                      count: Option<String>| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::Tab)
                .aria_label(match &count {
                    Some(count) => format!("{label}, {count} unread"),
                    None => label.to_owned(),
                })
                .aria_selected(shown == view)
                .relative()
                .flex_1()
                .h(px(metric::TOUCH))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(metric::TIGHT_GAP))
                .rounded(radius::of(radius::CONTROL))
                .text_points(text::BASE)
                .text_color(rgb(color::MUTED))
                .when(shown == view, |tab| {
                    tab.bg(gpui::Rgba::from(tint::SELECTED))
                        .font_weight(weight::SEMIBOLD)
                        .text_color(rgb(color::TEXT))
                })
                .child(label)
                .children(count.map(|count| {
                    div()
                        .debug_selector(move || format!("{id}-count"))
                        .text_points(text::SMALL)
                        .font_weight(weight::BOLD)
                        .text_color(rgb(color::TEXT))
                        .child(count)
                }))
                .children(qa)
                .on_click(cx.listener(move |this, _, _, cx| this.show_sidebar_view(view, cx)))
        };
        use crate::qa_ax::ids;
        div()
            .id("sidebar-view-switch")
            .debug_selector(|| "sidebar-view-switch".into())
            .role(Role::TabList)
            .flex_none()
            .flex()
            .gap(px(metric::INLINE_GAP))
            .px(px(metric::INLINE_GAP))
            .child(option(
                "sidebar-view-hosts",
                crate::qa_ax::mark(ids::SIDEBAR_VIEW_HOSTS, HOSTS),
                HOSTS,
                SidebarView::Hosts,
                None,
            ))
            .child(option(
                "sidebar-view-inbox",
                crate::qa_ax::mark(ids::SIDEBAR_VIEW_INBOX, INBOX),
                INBOX,
                SidebarView::Inbox,
                count,
            ))
            .into_any_element()
    }

    /// The Inbox's groups over the agents the filter left. An agent whose
    /// host is gone since the last read has no line and is not drawn; of the
    /// others only those in sight are built (`list_window`).
    pub(in crate::shell) fn inbox_groups(
        &self,
        view: ListView,
        hosts: &[HostEntry],
        agents: &[AgentLine],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let sections = self.listed_sections(agents);
        let tab = |row: &Row| tab_of(row, agents);
        let groups = tabs::entries(&sections, tab, &self.shell.inbox.open_tabs);
        // Every row has a line in `agents` (`listed_sections`).
        let height = self
            .shell
            .sidebar
            .sidebar_row_height(crate::shell::sidebar::AGENT_ROW_HEIGHT);
        let length = groups
            .iter()
            .map(|(_, entries)| metric::HEADING_ROW + entries.len() as f32 * height)
            .sum();
        let empty = groups.is_empty();
        let mut drawn = ListWindow::new(view, length);
        for (group, entries) in groups {
            drawn.row(metric::HEADING_ROW, false, || {
                group_heading(group, entries.len())
            });
            for entry in entries {
                match entry {
                    Entry::Agent(row) => {
                        let pane = super::feed::identity(&row.key).pane;
                        let object = RenameObject::Pane(pane);
                        let editing = self.shell.rename.editing(RenameAnchor::AgentRow, &object);
                        drawn.try_row(height, editing, || {
                            self.inbox_row_element(row, hosts, agents, cx)
                        });
                    }
                    Entry::Tab(folded) => {
                        let line = agents.iter().find(|line| {
                            line.row.tab == folded.key.2
                                && line.space_id.as_deref() == Some(folded.key.1.as_str())
                                && line.row.identity.host == super::feed::saved_host(&folded.key.0)
                        });
                        drawn.try_row(height, false, || {
                            line.map(|line| self.tab_row_element(folded, line, cx))
                        });
                    }
                }
            }
        }
        let mut drawn = drawn.finish();
        if empty {
            drawn.push(
                div()
                    .debug_selector(|| "inbox-empty".into())
                    .p(px(metric::SIDE))
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(if self.sidebar_filter().trim().is_empty() {
                        "No agents on your connected hosts"
                    } else {
                        "No agents match the filter"
                    })
                    .into_any_element(),
            );
        }
        drawn
    }
}

/// The agent's line in the sidebar's list.
fn line_of<'a>(row: &Row, agents: &'a [AgentLine]) -> Option<&'a AgentLine> {
    let id = super::feed::identity(&row.key);
    agents.iter().find(|line| line.row.identity == id)
}

fn tab_of(row: &Row, agents: &[AgentLine]) -> Option<tabs::TabKey> {
    let line = line_of(row, agents).filter(|line| line.row.tab > 0)?;
    Some((row.key.host.clone(), line.space_id.clone()?, line.row.tab))
}

impl Smoke {
    fn listed_sections(&self, agents: &[AgentLine]) -> Vec<(Group, Vec<Row>)> {
        let mut sections = self.inbox_sections();
        for (_, rows) in &mut sections {
            rows.retain(|row| line_of(row, agents).is_some());
        }
        sections
    }

    /// The agents with a row of their own, in the Inbox's order.
    pub(in crate::shell) fn inbox_agents(&self, agents: &[AgentLine]) -> Vec<AgentIdentity> {
        let sections = self.listed_sections(agents);
        let tab = |row: &Row| tab_of(row, agents);
        tabs::entries(&sections, tab, &self.shell.inbox.open_tabs)
            .into_iter()
            .flat_map(|(_, entries)| entries)
            .filter_map(|entry| match entry {
                Entry::Agent(row) => Some(super::feed::identity(&row.key)),
                Entry::Tab(_) => None,
            })
            .collect()
    }

    fn inbox_row_element(
        &self,
        row: &Row,
        hosts: &[HostEntry],
        agents: &[AgentLine],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = super::feed::identity(&row.key);
        let line = agents.iter().find(|line| line.row.identity == id)?;
        let host = hosts
            .iter()
            .find(|host| host.host == id.host && host.kind == id.kind)?;
        let mark = RowMark {
            unread: row.unread,
            inbox: Some(row),
            says: self.shell.inbox.escapes.says(&id),
        };
        Some(self.agent_row(line, host, mark, cx))
    }

    /// One row for a tab's agents that need nothing; a tap shows them.
    fn tab_row_element(&self, tab: TabRow, line: &AgentLine, cx: &mut Context<Self>) -> AnyElement {
        let TabRow {
            key,
            working,
            agents,
            open,
        } = tab;
        let name = line
            .tab_name
            .clone()
            .unwrap_or_else(|| format!("Tab {}", key.2));
        let count = format!("{working}/{agents} working");
        let place = line.place(&self.setup.host_name(&line.row.identity.host));
        let id = format!("inbox-tab-{}-{}", key.1.escape_default(), key.2);
        let height = self
            .shell
            .sidebar
            .sidebar_row_height(crate::shell::sidebar::AGENT_ROW_HEIGHT);
        let icon = if open { Icon::Down } else { Icon::Right };
        div()
            .id(gpui::ElementId::Name(id.clone().into()))
            .debug_selector(move || id)
            .role(Role::Button)
            .aria_label(format!("{name}, {count}, {place}"))
            .aria_expanded(open)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(metric::TIGHT_GAP))
            .h(px(height))
            .pl(px(metric::INSET))
            .pr(px(metric::SIDE))
            .child(icon.draw(color::MUTED))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .line_height(text_size::line(text::AGENT_LINE))
                    .child(div().truncate().child(name))
                    .child(
                        div()
                            .truncate()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(place),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(count),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let open = &mut this.shell.inbox.open_tabs;
                if !open.remove(&key) {
                    open.insert(key.clone());
                }
                cx.notify();
            }))
            .into_any_element()
    }
}

fn group_heading(group: Group, rows: usize) -> AnyElement {
    let id = match group {
        Group::NeedsYou => "inbox-group-needs-you",
        Group::Done => "inbox-group-done",
        Group::Working => "inbox-group-working",
        Group::Idle => "inbox-group-idle",
    };
    div()
        .debug_selector(move || id.to_owned())
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(metric::HEADING_ROW))
        .px(px(metric::SIDE))
        .text_points(text::SMALL)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(color::MUTED))
        .child(group.label())
        .child(rows.to_string())
        .into_any_element()
}

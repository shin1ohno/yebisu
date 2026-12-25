//! L3: draws the sidebar list and routes its taps. Owner: L3.
use super::{
    HOST_ROW_HEIGHT, SPACE_ROW_HEIGHT, SidebarState, cursor,
    family_rows::{self, FamilyRow},
    icons::Icon,
    long_press::{PressedRow, control_click, long_press_layer},
    model::{
        AgentLine, HostEntry, HostLink, OfflineReason, host_link, order_hosts, record_live,
        snapshot_content,
    },
    terminals,
};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    board::{Target, snapshot},
    layout::{SIDEBAR_HEADER_HEIGHT, SIDEBAR_HEADER_PADDING},
    settings::sidebar_view::SidebarView,
    shell::{
        HerdrKind, filter,
        herdr2_frame::{
            machine_rows::{bounded, with_machines},
            sidebar::{CoreRow, herdr2_hosts},
        },
        pane_map::{mini::space_maps, model::SpaceMaps},
        sidebar_list::{ListHost, ListRow, ListSpace, merge, sources, with_forwards},
        style::{color, metric, radius, text, tint, weight},
    },
    terminal_view::TerminalView,
};
use gpui::{
    AnyElement, ClickEvent, Context, Hsla, MouseButton, MouseDownEvent, Role, div, prelude::*, px,
    rgb,
};

/// The list's heading and Simulator scroll anchor.
pub(crate) const HOSTS_HEADING: &str = "HOSTS";
pub(crate) const AGENTS_HEADING: &str = "AGENTS";

// Main.dc.html:25, :52, :66, :101. ModsMax.dc.html:85.
pub(super) const HEADER_GAP: f32 = 4.;
const SPACE_TRAILING: f32 = metric::INSET;
const SPACE_LINE_GAP: f32 = metric::SEGMENT_INSET;
const NEEDS_BADGE_PADDING: f32 = metric::TIGHT_GAP;
const ERROR_BADGE_PADDING: f32 = 5.;

/// What a sidebar row does when tapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SidebarTap {
    Host(String),
    Space {
        host: String,
        id: String,
        boot: String,
        generation: u64,
    },
    Agent {
        host: String,
        pane: String,
        boot: String,
        generation: u64,
    },
}

/// The sidebar's rows for a query (`Smoke::sidebar_rows`).
pub(in crate::shell) struct SidebarRows {
    pub(in crate::shell) hosts: Vec<HostEntry>,
    pub(in crate::shell) rows: Vec<ListRow>,
    /// The agents the query names, in AGENTS order.
    pub(in crate::shell) agents: Vec<AgentLine>,
    /// AGENTS as drawn: helpers under the agent that started them.
    pub(in crate::shell) families: Vec<FamilyRow>,
}

/// Host rows for every reader this app holds, in the saved Hosts order.
/// The receive order is recorded when updates arrive (`record_live`); this
/// records again only to cover a reader no update has reached yet.
pub(crate) fn host_entries<'a>(
    state: &SidebarState,
    current: &TerminalView,
    hidden: impl IntoIterator<Item = (&'a String, &'a TerminalView)>,
) -> Vec<HostEntry> {
    let mut hosts = Vec::new();
    for (host, terminal) in hidden
        .into_iter()
        .map(|(h, t)| (h.as_str(), t))
        .chain(std::iter::once((
            current.reconnect.target.as_str(),
            current,
        )))
    {
        if host.is_empty() {
            continue;
        }
        let kind = terminal.herdr_kind();
        let live = &terminal.live;
        let link = host_link(live);
        let mut entry = HostEntry::new(host, kind, link);
        entry.selected = std::ptr::eq(terminal, current);
        entry.generation = terminal.link.generation;
        record_live(state, host, kind, live);
        if let (HostLink::Connected, HerdrKind::Herdr1, Some(snap)) = (link, kind, snapshot(live)) {
            entry.boot = snap.boot_id.clone();
            let (mut spaces, agents) = snapshot_content(host, snap, state);
            for space in &mut spaces {
                space.current &= entry.selected;
            }
            entry = entry.with_content(spaces, agents);
            entry.terminals = terminals::herdr1(snap);
        }
        hosts.push(entry);
    }
    order_hosts(&mut hosts, &state.host_order);
    hosts
}

/// Keep the identity of the connection the rendered space came from.
#[cfg(test)]
pub(super) fn space_tap(host: &HostEntry, space: &super::model::SpaceEntry) -> SidebarTap {
    ListSpace {
        host: host.host.clone(),
        kind: host.kind,
        entry: space.clone(),
        boot: host.boot.clone(),
        generation: host.generation,
    }
    .tap()
}

fn heading(text: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(metric::HEADING_ROW))
        .px(px(metric::SIDE))
        .text_points(text::SMALL)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(color::MUTED))
        .child(text)
        .when(text == AGENTS_HEADING, |row| {
            row.relative()
                .mt(px(metric::HEADING_GAP))
                .child(div().font_weight(weight::MEDIUM).child("Needs you first"))
                // An inert place the agent-menu QA presses to dismiss a menu.
                .children(crate::qa_ax::mark(
                    crate::qa_ax::ids::SIDEBAR_AGENTS_HEADING,
                    AGENTS_HEADING,
                ))
        })
}

/// A heading inside AGENTS.
fn group_name(index: usize, name: String) -> gpui::Div {
    div()
        .debug_selector(move || format!("sidebar-agent-group-{index}"))
        .flex_none()
        .px(px(metric::SIDE))
        .pt(px(metric::TIGHT_GAP))
        .text_points(text::SMALL)
        .font_weight(weight::MEDIUM)
        .text_color(rgb(color::MUTED))
        .truncate()
        .child(name)
}

/// The QA accessibility mark of a host row (UI test redesign S6): only P15's
/// fixture hosts have one, labelled with the host name.
fn host_mark(host: &str, name: &str) -> Option<AnyElement> {
    use crate::qa_ax::ids;
    match (host, name) {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        (crate::p15_settings_view::ENTRY_ALPHA, _)
            if crate::p15_settings_view::entry_fixture_enabled() =>
        {
            crate::qa_ax::mark(ids::SIDEBAR_HOST_ENTRY_ALPHA, "alpha")
        }
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        (crate::p15_settings_view::ENTRY_BETA, _)
            if crate::p15_settings_view::entry_fixture_enabled() =>
        {
            crate::qa_ax::mark(ids::SIDEBAR_HOST_ENTRY_BETA, "beta")
        }
        ("qa-alpha", _) => crate::qa_ax::mark(ids::SIDEBAR_HOST_QA_ALPHA, "qa-alpha"),
        ("qa-beta", _) => crate::qa_ax::mark(ids::SIDEBAR_HOST_QA_BETA, "qa-beta"),
        // scripts/ios/forward-check.py saves its private sshd under this name.
        (_, "forward-qa") => crate::qa_ax::mark(ids::SIDEBAR_HOST_FORWARD_QA, "forward-qa"),
        _ => None,
    }
}

pub(super) fn second_line(text: String) -> gpui::Div {
    div()
        .text_points(text::SECONDARY)
        .text_color(rgb(color::MUTED))
        .min_w_0()
        .truncate()
        .child(text)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Dot {
    pub(super) color: u32,
    pub(super) stroke: f32,
}

impl Dot {
    pub(super) fn filled(color: u32) -> Self {
        Self { color, stroke: 0. }
    }

    pub(super) fn draw(self) -> gpui::Div {
        div()
            .size(px(metric::DOT))
            .flex_none()
            .rounded_full()
            .when(self.stroke == 0., |dot| dot.bg(rgb(self.color)))
            .when(self.stroke > 0., |mut dot| {
                let stroke = Some(px(self.stroke).into());
                let widths = &mut dot.style().border_widths;
                widths.top = stroke;
                widths.right = stroke;
                widths.bottom = stroke;
                widths.left = stroke;
                dot.border_color(rgb(self.color))
            })
    }
}

pub(super) fn host_dot(link: HostLink) -> Dot {
    match link {
        HostLink::Connected => Dot::filled(color::GREEN),
        HostLink::Connecting => Dot {
            color: color::YELLOW,
            stroke: metric::RING,
        },
        HostLink::Offline(OfflineReason::NotConnected | OfflineReason::NoAnswer) => Dot {
            color: color::MUTED,
            stroke: metric::RING,
        },
        HostLink::Offline(_) => Dot::filled(color::RED),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Badge {
    pub(super) ink: u32,
    pub(super) fill: Option<u32>,
    pub(super) outline: bool,
}

impl Badge {
    pub(super) fn for_tag(tag: &str) -> Self {
        if tag == "Error" {
            Self {
                ink: color::RED,
                fill: None,
                outline: true,
            }
        } else {
            Self {
                ink: color::BACKGROUND,
                fill: Some(color::YELLOW),
                outline: false,
            }
        }
    }

    fn draw(self, name: &'static str) -> gpui::Div {
        div()
            .flex_none()
            .rounded(radius::of(radius::BADGE))
            .text_points(text::SMALL)
            .font_weight(weight::BOLD)
            .text_color(rgb(self.ink))
            .when_some(self.fill, |tag, color| tag.bg(rgb(color)))
            .when(self.outline, |tag| {
                tag.px(px(ERROR_BADGE_PADDING))
                    .border_1()
                    .border_color(rgb(self.ink))
            })
            .when(!self.outline, |tag| {
                tag.px(px(NEEDS_BADGE_PADDING)).py(px(metric::LINE))
            })
            .child(name)
    }
}

impl Smoke {
    /// Taps go through PR 40's `input_transition`, like the board's.
    pub(crate) fn sidebar_tap(&mut self, tap: SidebarTap) -> crate::Result<()> {
        self.input_transition(|this| match tap {
            SidebarTap::Host(host) => {
                this.shell.sidebar.reveal_host(&host);
                this.select_host_inner(&host);
                Ok(())
            }
            SidebarTap::Space {
                host,
                id,
                boot,
                generation,
            } => this.navigate_board_inner(&host, Target::Space(id), &boot, generation),
            SidebarTap::Agent {
                host,
                pane,
                boot,
                generation,
            } => this.navigate_board_inner(&host, Target::Agent(pane), &boot, generation),
        })
    }

    pub(super) fn tap_row(
        &mut self,
        tap: SidebarTap,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        window.dismiss_virtual_keyboard();
        if let Err(e) = self.sidebar_tap(tap) {
            self.terminal.live.status = e.to_string();
        }
        cx.notify();
    }

    pub(crate) fn render_sidebar_header(
        &mut self,
        leading: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.flush_sidebar_pins(cx);
        let leading = if leading == SIDEBAR_HEADER_PADDING {
            metric::INLINE_GAP
        } else {
            leading
        };
        div()
            .id("sidebar-header")
            .flex_none()
            .h(px(SIDEBAR_HEADER_HEIGHT))
            .flex()
            .items_center()
            .gap(px(HEADER_GAP))
            .pl(px(leading))
            .pr(px(metric::INLINE_GAP))
            .child(
                Icon::Collapse
                    .button("shell-sidebar-toggle", "Collapse sidebar", true)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::SIDEBAR_COLLAPSE,
                        "Collapse sidebar",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_sidebar();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("sidebar-title")
                    .debug_selector(|| "sidebar-title".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_points(text::NAME)
                    .font_weight(weight::SEMIBOLD)
                    .child("yebisu"),
            )
            .child(self.render_filter_field(cx))
            .child(self.render_new_space_button(cx))
            .into_any_element()
    }

    /// What the list shows for `query`: the host entries, the host rows with
    /// the spaces the query and the collapsed hosts leave (in drawing order),
    /// and the AGENTS lines. The search panel builds its results from the
    /// same rows (`search::results::build`).
    pub(in crate::shell) fn sidebar_rows(&mut self, query: &str) -> SidebarRows {
        let state = &mut self.shell.sidebar;
        state.notice_selected_host(&self.terminal.reconnect.target);
        let mut hosts = sources(
            host_entries(
                state,
                &self.terminal,
                self.board.hidden.iter().chain(&self.board.hidden_core),
            ),
            herdr2_hosts(state, &self.terminal, &self.board.hidden_core),
        );
        let saved = &self.setup.hosts;
        for host in saved {
            if !hosts.iter().any(|entry| entry.host == *host) {
                hosts.push(HostEntry::new(
                    host,
                    HerdrKind::Herdr1,
                    HostLink::Offline(OfflineReason::NotConnected),
                ));
            }
        }
        if state.host_order.is_empty() {
            order_hosts(&mut hosts, saved);
        } else {
            order_hosts(&mut hosts, &state.host_order);
        }
        let all = self.with_machine_inks(self.shell.sidebar.ordered_agents(&hosts));
        let setup = &self.setup;
        let host_text = |host: &str| setup.host_text(host);
        let agents = filter::filter_lines(all.clone(), &hosts, query, &host_text);
        let looking = !query.trim().is_empty();
        let asked = (query, &host_text as &dyn Fn(&str) -> String);
        let families = family_rows::families(&hosts, all, asked, &self.shell.sidebar);
        let merged = with_machines(merge(&hosts, setup), &hosts);
        let rows: Vec<ListRow> = with_forwards(merged, &self.forwards)
            .into_iter()
            .filter(|row| match row {
                ListRow::Host(_) => true,
                // Not hidden by a collapsed host: a running forward stays in view.
                ListRow::Forward(forward) => {
                    let host = setup.host_text(&forward.host);
                    filter::matches(query, &format!("{} {host}", forward.remote))
                }
                ListRow::Space(space) => {
                    let host = setup.host_text(&space.host);
                    (looking || !self.shell.sidebar.host_collapsed(&space.host))
                        && filter::matches(query, &format!("{} {host}", space.entry.name))
                }
                ListRow::Machine(terminal) => {
                    let host = setup.host_text(&terminal.host);
                    (looking || !self.shell.sidebar.host_collapsed(&terminal.host))
                        && filter::matches(query, &format!("{} {host}", terminal.name()))
                }
            })
            .collect();
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        if crate::offline_doc_qa::enabled() {
            crate::offline_doc_qa::observe(&hosts, &rows);
        }
        SidebarRows {
            hosts,
            rows,
            agents,
            families,
        }
    }

    /// The same sidebar serves both daemon types, with the sessions supplied
    /// by Herdr 2 replacing their sessionless connection entries.
    pub(crate) fn render_sidebar_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.check_sidebar_cursor();
        let query = self.sidebar_filter().to_owned();
        let SidebarRows {
            hosts,
            rows,
            agents,
            families,
        } = self.sidebar_rows(&query);
        let mut list = div()
            .id("sidebar-list")
            .debug_selector(|| "sidebar-list".into())
            .flex()
            .flex_col()
            .w_full()
            .min_h_full()
            .on_scroll(cx.listener(|this, event, _, cx| {
                // The row a menu is about moves away from it.
                if this.shell.sidebar.menu_open() {
                    this.shell.sidebar.close_menus();
                    cx.notify();
                }
                this.swipe_goes_on(event, cx);
            }));
        let inbox = self.shell.sidebar.view == SidebarView::Inbox;
        // A filter looks through the folded rows too.
        let folded = self.shell.sidebar.hosts_folded && query.trim().is_empty();
        if !inbox {
            list = list
                .child(self.hosts_heading(folded, cx))
                .children(crate::qa_ax::mark(
                    crate::qa_ax::ids::SIDEBAR_LIST,
                    HOSTS_HEADING,
                ));
        }
        // While a filter is set (also with results), the list says so and
        // offers to clear it, in the normal and the compact layout.
        list = list.children(self.render_filter_banner(cx));
        list = if inbox {
            list.children(self.inbox_groups(&hosts, &agents, cx))
        } else {
            let mut rows = rows;
            // A running forward stays in view.
            rows.retain(|row| !folded || matches!(row, ListRow::Forward(_)));
            self.hosts_and_agents(list, rows, &hosts, families, cx)
        };
        let menu = self.render_long_press_menu(cx);
        let agent_menu = self.render_agent_menu(cx);
        list.children(menu).children(agent_menu).into_any_element()
    }

    /// The Hosts view: hosts, spaces and forwards, then AGENTS.
    fn hosts_and_agents(
        &self,
        mut list: gpui::Stateful<gpui::Div>,
        rows: Vec<ListRow>,
        hosts: &[HostEntry],
        families: Vec<FamilyRow>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut first_forward = true;
        let maps = self.space_maps();
        for (row, more) in bounded(rows) {
            match row {
                ListRow::Host(host) => list = list.child(self.host_row(&host, cx)),
                ListRow::Forward(forward) => {
                    list = list.child(self.forward_row(&forward, first_forward, cx));
                    first_forward = false;
                }
                ListRow::Space(space) => {
                    let key = (space.host.clone(), space.kind, space.entry.id.clone());
                    list = list.child(self.space_row(&space, maps.get(&key), cx));
                }
                ListRow::Machine(row) => {
                    list = list.child(self.machine_row(&row, more, cx));
                }
            }
        }
        if !families.is_empty() {
            list = list.child(heading(AGENTS_HEADING));
            let by = self.shell.sidebar.agent_groups;
            let name = |host: &str| self.setup.host_name(host);
            for (index, (name, rows)) in family_rows::grouped(families, by, hosts, name)
                .into_iter()
                .enumerate()
            {
                // One agent under its own name needs no heading.
                let alone =
                    rows.len() == 1 && rows.first().map(|row| &row.line.shown) == name.as_ref();
                if let Some(name) = name.filter(|_| !alone) {
                    list = list.child(group_name(index, name));
                }
                for family in &rows {
                    let id = &family.line.row.identity;
                    if let Some(host) = hosts
                        .iter()
                        .find(|h| h.host == id.host && h.kind == id.kind)
                    {
                        list = list.child(self.family_row(family, host, cx));
                    }
                }
            }
        }
        list
    }

    fn host_row(&self, host: &ListHost, cx: &mut Context<Self>) -> AnyElement {
        let target = host.name.destination().to_owned();
        let tap = SidebarTap::Host(target.clone());
        let press = PressedRow::Host(target.clone());
        let clicked = press.clone();
        let secondary = press.clone();
        let connection = host.link();
        let expanded =
            connection == HostLink::Connected && !self.shell.sidebar.host_collapsed(&target);
        let name = host.name.to_string();
        let arrow = if expanded { Icon::Down } else { Icon::Right };
        let label = format!("{} {name}", if expanded { "Collapse" } else { "Expand" });
        let retry_target = target.clone();
        let row_id = format!("sidebar-host-{target}");
        let chevron_id = format!("sidebar-chevron-{target}");
        let qa = host_mark(&target, host.name.display());
        div()
            .id(gpui::ElementId::Name(row_id.clone().into()))
            .debug_selector(move || row_id.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(px(self.shell.sidebar.sidebar_row_height(HOST_ROW_HEIGHT)))
            .pl(px(metric::SIDE))
            .pr(px(metric::INLINE_GAP))
            .gap(px(metric::ROW_GAP))
            .child(host_dot(connection).draw())
            .child(
                div()
                    .id("host-title")
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .h_full()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_points(text::NAME)
                            .font_weight(weight::BOLD)
                            .child(name),
                    )
                    .child(second_line(host.connection_detail()))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if let Some(at) = control_click(event) {
                            this.secondary_row_press(clicked.clone(), at);
                            cx.notify();
                            return;
                        }
                        this.tap_row(tap.clone(), window, cx);
                        if matches!(connection, HostLink::Offline(_)) {
                            this.start_host_connection(retry_target.clone(), cx);
                        }
                    })),
            )
            .child(self.host_add_button(host, cx))
            .child(
                div()
                    .id(gpui::ElementId::Name(chevron_id.clone().into()))
                    .debug_selector(move || chevron_id.clone())
                    .role(Role::Button)
                    .aria_label(label)
                    .aria_expanded(expanded)
                    .size(px(metric::TOUCH))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .child(arrow.draw(color::MUTED))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        match connection {
                            HostLink::Connected => this.shell.sidebar.toggle_host(&target),
                            HostLink::Offline(_) => {
                                this.tap_row(SidebarTap::Host(target.clone()), window, cx);
                                this.start_host_connection(target.clone(), cx);
                            }
                            HostLink::Connecting => {}
                        }
                        cx.notify();
                    })),
            )
            .child(long_press_layer(press, cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.secondary_row_press(secondary.clone(), event.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .children(qa)
            .into_any_element()
    }

    fn space_row(
        &self,
        row: &ListSpace,
        maps: Option<&SpaceMaps>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tap = row.tap();
        let (host, kind, boot, generation) =
            (row.host.clone(), row.kind, row.boot.clone(), row.generation);
        let space = &row.entry;
        let core_target = CoreRow::Space(space.id.clone());
        let tags = space
            .tags()
            .into_iter()
            .map(|tag| Badge::for_tag(tag).draw(tag));
        let press = PressedRow::Space {
            host: host.clone(),
            id: space.id.clone(),
            name: space.name.clone(),
        };
        let at = cursor::At::Space {
            host: host.clone(),
            kind,
            id: space.id.clone(),
        };
        let id = at.id();
        let cursor = self.cursor_mark(&at, cx);
        let detail_id = format!("{id}-detail");
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        let fixture_mark = if crate::offline_doc_qa::enabled() && host == "qa-alpha" {
            match space.id.as_str() {
                "default\0sp00000000000000000000000000000015" => crate::qa_ax::mark(
                    crate::qa_ax::ids::OFFLINE_DOC_SPACE_FIRST,
                    "First document space",
                ),
                "default\0sp00000000000000000000000000000016" => crate::qa_ax::mark(
                    crate::qa_ax::ids::OFFLINE_DOC_SPACE_SECOND,
                    "Second document space",
                ),
                _ => None,
            }
        } else {
            None
        };
        let probe = space.current.then(|| Self::row_probe(id.clone(), cx));
        let dot_id = format!("{id}-dot");
        let tabs_id = format!("{id}-tabs");
        div()
            .id(gpui::ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .role(Role::Button)
            .aria_label(space.name.clone())
            .aria_selected(space.current)
            .relative()
            .flex()
            .flex_none()
            .flex_col()
            .justify_center()
            .h(px(self.shell.sidebar.sidebar_row_height(SPACE_ROW_HEIGHT)))
            .pl(px(metric::SPACE_INDENT + space.nested_indent()))
            .pr(px(SPACE_TRAILING))
            .gap(px(SPACE_LINE_GAP))
            .when(space.current, |row| {
                row.bg(Hsla::from(tint::CURRENT_ROW)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(px(metric::CURRENT_LINE))
                        .bg(rgb(color::ACCENT)),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(metric::INLINE_GAP))
                    .min_w_0()
                    .child(
                        Dot::filled(space.dot.dot_color())
                            .draw()
                            .debug_selector(move || dot_id),
                    )
                    .child(self.space_name(row, cx))
                    .child(
                        div()
                            .flex_none()
                            .text_points(text::SMALL)
                            .text_color(rgb(color::MUTED))
                            .debug_selector(move || tabs_id)
                            .child(space.tab_count()),
                    )
                    .children(tags),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .pl(px(metric::DETAIL_INDENT))
                    .child(second_line(space.detail.clone()).debug_selector(move || detail_id))
                    .child(div().flex_1().min_w(px(metric::TIGHT_GAP)))
                    .children(maps.map(space_maps)),
            )
            .when(
                cfg!(all(
                    target_os = "ios",
                    target_abi = "sim",
                    feature = "test-support"
                )),
                |row| {
                    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
                    {
                        row.children(fixture_mark)
                    }
                    #[cfg(not(all(
                        target_os = "ios",
                        target_abi = "sim",
                        feature = "test-support"
                    )))]
                    {
                        row
                    }
                },
            )
            .children(probe)
            .children(cursor)
            // Herdr 1 and Herdr 2 rows open the same menu (#231): a long
            // press, a secondary click or a Control-click.
            .child(long_press_layer(press.clone(), cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let press = press.clone();
                    move |this, event: &MouseDownEvent, _, cx| {
                        this.secondary_row_press(press.clone(), event.position);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if let Some(at) = control_click(event) {
                    this.secondary_row_press(press.clone(), at);
                    cx.notify();
                    return;
                }
                match kind {
                    HerdrKind::Herdr1 => this.tap_row(tap.clone(), window, cx),
                    HerdrKind::Herdr2 => {
                        window.dismiss_virtual_keyboard();
                        this.tap_core_row(&host, &boot, generation, core_target.clone(), cx);
                    }
                }
            }))
            .into_any_element()
    }

    pub(super) fn tap_core_row(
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
}

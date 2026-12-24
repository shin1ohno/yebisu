//! Draws a group's row in the sidebar and takes its taps (#1136).
use super::{GONE, JOIN_WAIT, Joining, ListGroup, identity, menu::GroupMenu};
use crate::{
    app::Smoke,
    board::snapshot,
    shell::{
        HerdrKind,
        rename::{RenameAnchor, RenameObject, RenameTarget},
        sidebar::{
            AGENT_ROW_HEIGHT,
            icons::Icon,
            long_press::row_press_layer,
            view::{Badge, Dot},
        },
        sidebar_list::ListRow,
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, Role, div, prelude::*, px, rgb,
};
use std::time::Instant;

/// "1 space", "3 spaces".
fn count(spaces: usize) -> String {
    format!("{spaces} {}", if spaces == 1 { "space" } else { "spaces" })
}

/// The row's spoken name: what a folded group hides is said, not only shown.
fn spoken(group: &ListGroup) -> String {
    let mut parts = vec![group.name.clone(), "group".into(), count(group.spaces)];
    parts.extend(group.tags.iter().map(|tag| (*tag).to_owned()));
    parts.join(", ")
}

impl Smoke {
    /// The sidebar's rows with the groups in them (`sidebar_rows` keeps the
    /// plain list: the search panel finds a space in a folded group).
    pub(in crate::shell) fn group_sidebar_rows(
        &mut self,
        rows: Vec<ListRow>,
        query: &str,
        cx: &mut Context<Self>,
    ) -> Vec<ListRow> {
        self.flush_space_groups(cx);
        let filtered = !query.trim().is_empty();
        self.shell.sidebar.groups.arrange(rows, filtered)
    }

    pub(in crate::shell) fn group_row(
        &self,
        group: &ListGroup,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, open) = (group.id, group.open);
        let row_id = format!("sidebar-group-{}-{}", group.host, group.name);
        let host = group.host.clone();
        let press_host = host.clone();
        let arrow = if open { Icon::Down } else { Icon::Right };
        div()
            .id(gpui::ElementId::Name(format!("sidebar-group-{id}").into()))
            .debug_selector(move || row_id.clone())
            .role(Role::Button)
            .aria_label(spoken(group))
            .aria_expanded(open)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .h(px(self.shell.sidebar.sidebar_row_height(AGENT_ROW_HEIGHT)))
            .pl(px(metric::SPACE_INDENT))
            .pr(px(metric::INLINE_GAP))
            .child(Dot::filled(group.dot.dot_color()).draw())
            .child(
                self.renamable(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_points(text::NAME)
                        .font_weight(weight::SEMIBOLD),
                    "",
                    RenameAnchor::GroupRow,
                    RenameObject::Group(id),
                    group.name.clone(),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .text_points(text::SMALL)
                    .text_color(rgb(color::MUTED))
                    .child(count(group.spaces)),
            )
            .children(group.tags.iter().map(|tag| Badge::for_tag(tag).draw(tag)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_end()
                    .pr(px((metric::TOUCH - CHEVRON) / 2.))
                    .child(arrow.draw(color::MUTED)),
            )
            .child(row_press_layer(cx, move |this, at| {
                this.open_group_menu(GroupMenu::Group {
                    host: press_host.clone(),
                    id,
                    at,
                });
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let host = host.clone();
                    move |this, event: &MouseDownEvent, _, cx| {
                        this.open_group_menu(GroupMenu::Group {
                            host: host.clone(),
                            id,
                            at: event.position,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                // iPadOS treats a Control-click as a secondary click.
                if let ClickEvent::Mouse(click) = event
                    && crate::edit_menu_gestures::secondary_press(
                        click.down.button,
                        &click.down.modifiers,
                    )
                {
                    this.open_group_menu(GroupMenu::Group {
                        host: host.clone(),
                        id,
                        at: click.down.position,
                    });
                } else {
                    this.toggle_space_group(id, open, cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// A tap on a group drawn `open`. A filter holds every group open.
    pub(super) fn toggle_space_group(&mut self, id: u64, open: bool, cx: &mut Context<Self>) {
        if self.sidebar_filter().trim().is_empty() {
            self.shell.sidebar.groups.toggle(id, open);
            self.flush_space_groups(cx);
        }
    }

    /// Opens the rename field over the group's row.
    pub(super) fn begin_group_rename(&mut self, host: &str, id: u64) {
        let target = RenameTarget {
            host: host.to_owned(),
            // A group is this iPad's: no connection, boot or generation.
            kind: HerdrKind::Herdr1,
            boot: String::new(),
            generation: 0,
            object: RenameObject::Group(id),
        };
        self.begin_rename(target, RenameAnchor::GroupRow);
    }

    /// Why the group's name cannot change, or `None` when it can.
    pub(in crate::shell) fn group_rename_unavailable(&self, id: u64) -> Option<&'static str> {
        let groups = &self.shell.sidebar.groups;
        groups.name(id).is_none().then_some(GONE)
    }

    /// The rename field's committed text: saved on this iPad, never sent.
    pub(in crate::shell) fn commit_group_name(
        &mut self,
        id: u64,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        self.shell.sidebar.groups.book.get_mut().rename(id, text);
        self.flush_space_groups(cx);
    }

    /// "+" was used for `host`: when the space on screen is in a group
    /// there, the space it makes joins that group (`join_new_space`).
    pub(in crate::shell) fn expect_grouped_space(&mut self, host: &str, kind: HerdrKind) {
        self.shell.sidebar.groups.joining = None;
        let view = &self.terminal;
        if view.reconnect.target != host || view.herdr_kind() != kind || !view.live.connected {
            return;
        }
        let Some(shown) = identity::shown_space(view) else {
            return;
        };
        let spaces = identity::spaces(view);
        let groups = &mut self.shell.sidebar.groups;
        let Some(member) = spaces.iter().find(|space| space.id == shown) else {
            return;
        };
        let book = groups.book.get_mut();
        let group = book
            .groups(host)
            .iter()
            .find(|group| group.members.iter().any(|m| m.same_space(member)))
            .map(|group| group.id);
        groups.joining = group.map(|group| Joining {
            host: host.to_owned(),
            kind,
            boot: snapshot(&view.live).map_or_else(String::new, |s| s.boot_id.clone()),
            group,
            known: spaces.into_iter().map(|space| space.id).collect(),
            until: Instant::now() + JOIN_WAIT,
        });
    }

    /// Puts the awaited new space in its group once this iPad shows it. Any
    /// other host, boot or a late space ends the wait.
    pub(super) fn join_new_space(&mut self) {
        let Some(joining) = &self.shell.sidebar.groups.joining else {
            return;
        };
        let view = &self.terminal;
        let same = view.reconnect.target == joining.host
            && view.herdr_kind() == joining.kind
            && snapshot(&view.live).is_some_and(|shown| shown.boot_id == joining.boot)
            && Instant::now() < joining.until;
        let shown = identity::shown_space(view);
        let new = shown.filter(|id| !joining.known.contains(id));
        if same && new.is_none() {
            return;
        }
        let member = new
            .filter(|_| same)
            .and_then(|id| identity::spaces(view).into_iter().find(|s| s.id == id));
        let groups = &mut self.shell.sidebar.groups;
        if let Some(joining) = groups.joining.take()
            && let Some(member) = member
        {
            // The group may be gone or full by now: the space stays outside.
            let _ = groups
                .book
                .get_mut()
                .move_to(&joining.host, joining.group, member);
        }
    }
}

/// `Icon::Down`'s size, to line the arrow up with the host rows' arrows.
const CHEVRON: f32 = 14.;

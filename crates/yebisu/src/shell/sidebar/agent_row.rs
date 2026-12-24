//! L3: draws one agent's row, in AGENTS and in the Inbox. Owner: L3.
use super::{
    AGENT_ROW_HEIGHT, agent_icon,
    agent_menu::AgentMenu,
    icons::{self, Icon},
    long_press::agent_press_layer,
    model::{AgentLine, HostEntry},
    view::{Dot, SidebarTap, second_line},
};
use crate::shell::text_size::{drawn, line as line_height};
use crate::{
    app::Smoke,
    board::snapshot,
    shell::{
        HerdrKind,
        herdr2_frame::sidebar::CoreRow,
        inbox::{
            actions::AgentTarget,
            view::{RowMark, row_dot},
        },
        rename::{RenameAnchor, RenameObject},
        style::{color, metric, text, tint},
    },
};
use gpui::{
    AnyElement, ClickEvent, Context, Hsla, MouseButton, MouseDownEvent, Role, div, prelude::*, px,
    rgb,
};

// ModsMax.dc.html:85.
const PINNED_TRAILING: f32 = 36.;

impl Smoke {
    /// An agent's row, in AGENTS and in the Inbox.
    pub(in crate::shell) fn agent_row(
        &self,
        line: &AgentLine,
        host: &HostEntry,
        mark: RowMark<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = line.row.identity.clone();
        let tap = SidebarTap::Agent {
            host: id.host.clone(),
            pane: id.pane.clone(),
            boot: host.boot.clone(),
            generation: host.generation,
        };
        let pinned = self.shell.sidebar.is_agent_pinned(&id, &host.boot);
        let status = line.row.status;
        let host_name = self.setup.host_name(&id.host);
        let spoken = line.spoken(&host_name);
        let epoch = self.agent_epoch(&id);
        let press = AgentMenu {
            epoch: epoch.clone(),
            id: id.clone(),
            tap: tap.clone(),
            at: Default::default(),
        };
        let prefix = match id.kind {
            HerdrKind::Herdr1 => "sidebar-agent",
            HerdrKind::Herdr2 => "sidebar-core-agent",
        };
        let row_id = format!("{prefix}-{}-{}", id.host, id.pane.escape_default());
        let icon_row = row_id.clone();
        let name_id = format!("{row_id}-name");
        let height = self.shell.sidebar.sidebar_row_height(AGENT_ROW_HEIGHT);
        let unread = mark.unread.then(|| row_dot(&row_id, height));
        let boot = host.boot.clone();
        let generation = host.generation;
        // The rename QA's agent row (S7): the focused pane's, on Herdr 1.
        let current_agent = id.kind == HerdrKind::Herdr1
            && id.host == self.terminal.reconnect.target
            && snapshot(&self.terminal.live)
                .is_some_and(|s| s.focused_pane_id.as_deref() == Some(id.pane.as_str()));
        let swipe_id = row_id.clone();
        let target = AgentTarget {
            id: id.clone(),
            boot: boot.clone(),
            generation,
            epoch,
        };
        let row = div()
            .id(gpui::ElementId::Name(row_id.clone().into()))
            .debug_selector(move || row_id.clone())
            .role(Role::Button)
            .aria_label(match (pinned, mark.unread) {
                (true, true) => format!("Pinned: {spoken}, unread"),
                (true, false) => format!("Pinned: {spoken}"),
                (false, true) => format!("{spoken}, unread"),
                (false, false) => spoken,
            })
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(metric::ROW_GAP))
            .px(px(metric::SIDE))
            .when(self.agent_in_front(&id), |row| {
                row.aria_selected(true).bg(Hsla::from(tint::CURRENT_ROW))
            })
            .when(pinned, |row| {
                row.pr(px(PINNED_TRAILING)).child(
                    div()
                        .absolute()
                        .right(px(metric::SIDE))
                        .top(px((height - icons::PIN) / 2.))
                        .child(Icon::Pin.draw(color::TEXT)),
                )
            })
            .h(px(height))
            .children(unread)
            .child(Dot::filled(status.dot_color()).draw())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .line_height(line_height(text::AGENT_LINE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(metric::INLINE_GAP))
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(agent_icon::AGENTS.gap))
                                    .child(line.row.icon.tinted(
                                        &icon_row,
                                        agent_icon::AGENTS,
                                        line.notes.ink(),
                                    ))
                                    .child(
                                        self.renamable(
                                            div()
                                                .debug_selector(move || name_id)
                                                .flex_1()
                                                .min_w_0()
                                                .truncate(),
                                            &host.boot,
                                            RenameAnchor::AgentRow,
                                            RenameObject::Pane(id.pane.clone()),
                                            line.shown.clone(),
                                        ),
                                    ),
                            )
                            .children(line.notes.count.map(|count| count.draw(&icon_row)))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(drawn(text::SECONDARY))
                                    .font_weight(status.label_weight())
                                    .text_color(rgb(status.label_color()))
                                    .child(mark.word(status.label())),
                            ),
                    )
                    .child(
                        second_line(
                            mark.detail(line.second_line(&host_name, mark.inbox.is_some())),
                        )
                        .line_height(line_height(text::AGENT_LINE)),
                    ),
            )
            // Herdr 1 and Herdr 2 rows open the same menu (SH1-347): a long
            // press, a secondary click or a Control-click.
            .child(agent_press_layer(press.clone(), cx))
            .when(current_agent, |row| {
                row.children(crate::qa_ax::mark(
                    crate::qa_ax::ids::SIDEBAR_CURRENT_AGENT,
                    "Current agent",
                ))
            })
            // The agent-menu QA's Herdr 2 row (YEBISU_CORE_QA: only t2 is an agent).
            .when(id.kind == HerdrKind::Herdr2, |row| {
                row.children(crate::qa_ax::mark(
                    crate::qa_ax::ids::SIDEBAR_CORE_AGENT,
                    "Herdr 2 agent",
                ))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let press = press.clone();
                    move |this, event: &MouseDownEvent, _, cx| {
                        this.secondary_agent_press(press.clone(), event.position);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // iPadOS treats a Control-click as a secondary click.
                if let ClickEvent::Mouse(click) = event
                    && crate::edit_menu_gestures::secondary_press(
                        click.down.button,
                        &click.down.modifiers,
                    )
                {
                    this.secondary_agent_press(press.clone(), click.down.position);
                    cx.notify();
                    return;
                }
                match id.kind {
                    HerdrKind::Herdr1 => this.tap_row(tap.clone(), window, cx),
                    HerdrKind::Herdr2 => {
                        window.dismiss_virtual_keyboard();
                        this.tap_core_row(
                            &id.host,
                            &boot,
                            generation,
                            CoreRow::Agent(id.pane.clone()),
                            cx,
                        );
                    }
                }
            }))
            .into_any_element();
        match self.inbox_row(&line.row.identity) {
            Some(model) => self.swipe_row(&swipe_id, target, model, height, row, cx),
            // Not read yet: it swipes from the next tick on.
            None => row,
        }
    }
}

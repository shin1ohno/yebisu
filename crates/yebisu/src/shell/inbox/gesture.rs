//! Sideways swipes on agent rows. GPUI turns a finger into scroll events
//! locked to one axis; `yebisu_parity::gesture::RowSwipe` decides what they
//! mean. A vertical pan still scrolls the list, and a tap, a long press and
//! a secondary click reach the row as before.
use super::actions::AgentTarget;
use crate::{
    app::Smoke,
    layout::SIDEBAR_WIDTH,
    shell::{
        style::{color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Role, ScrollEvent, ScrollSource, TouchPhase, canvas, div, prelude::*, px,
    rgb,
};
use yebisu_parity::{
    gesture::{
        ActionSpec, LayoutDirection, Millis, Phase, RowActions, RowEffect, RowSwipe, Side, Source,
        Step,
    },
    inbox::{self, Action, Row},
};

/// Width of the button a swipe uncovers.
const BUTTON: f32 = 88.;

/// The one swipe of the agent rows on screen.
pub(super) type Swipes = RowSwipe<AgentTarget, Action>;

pub(crate) fn label(action: Action) -> &'static str {
    match action {
        Action::MarkRead => "Mark Read",
        Action::Pin => "Pin",
        Action::Unpin => "Unpin",
        Action::SendEsc => "Send Esc",
    }
}

/// The buttons on both sides of `row`: one each, and a swipe across the row
/// runs it.
fn actions(row: &Row) -> RowActions<Action> {
    let button = |side| {
        vec![ActionSpec {
            id: inbox::action(side, row),
            width: BUTTON,
            destructive: false,
            full_swipe: true,
        }]
    };
    RowActions {
        leading: button(inbox::Side::Leading),
        trailing: button(inbox::Side::Trailing),
    }
}

/// `event` as a step of a swipe; `None` for a momentum step without a phase
/// the reducer knows.
fn step(event: &ScrollEvent, now: u64) -> Step {
    let precise = event.delta.precise();
    let delta = event.delta.pixel_delta(px(0.));
    Step {
        phase: match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended => Phase::Ended,
            TouchPhase::Cancelled => Phase::Cancelled,
        },
        dx: delta.x.into(),
        dy: delta.y.into(),
        at: Millis(now),
        source: match event.source {
            ScrollSource::Touch => Source::Finger,
            ScrollSource::Pointer if precise => Source::Trackpad,
            ScrollSource::Pointer => Source::Wheel,
        },
    }
}

fn button(id: String, action: Action, side: Side, armed: bool) -> gpui::Stateful<gpui::Div> {
    let (fill, ink) = match (armed, side) {
        (true, _) => (color::ACCENT, color::BACKGROUND),
        (false, Side::Leading) => (color::UNREAD, color::TEXT),
        (false, Side::Trailing) => (color::SLATE, color::TEXT),
    };
    div()
        .id(gpui::ElementId::Name(id.clone().into()))
        .debug_selector(move || id)
        .role(Role::Button)
        .aria_label(label(action))
        .absolute()
        .top_0()
        .h_full()
        .flex()
        .items_center()
        .px(px(metric::INSET))
        .bg(rgb(fill))
        .text_color(rgb(ink))
        .text_points(text::SECONDARY)
        .font_weight(weight::SEMIBOLD)
        .child(label(action))
}

impl Smoke {
    /// `row`, drawn `height` tall, with its swipe actions. `id` is the row's
    /// own selector.
    pub(in crate::shell) fn swipe_row(
        &self,
        id: &str,
        target: AgentTarget,
        model: &Row,
        height: f32,
        row: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let swipes = &self.shell.inbox.swipes;
        let now = Millis(self.inbox_clock(cx));
        let offset = swipes.offset(&target, now);
        let moving = swipes.is_moving(now);
        let open = swipes.is_open(&target);
        let armed = swipes.armed(&target).is_some();
        let actions = actions(model);
        let side = LayoutDirection::LeftToRight.side(offset);
        let shown = side.and_then(|side| Some((side, actions.shown(side).first()?.id)));
        let started = target.clone();
        div()
            .id(gpui::ElementId::Name(format!("{id}-swipe").into()))
            .relative()
            .flex_none()
            .w_full()
            .h(px(height))
            // A scroller with no room of its own: GPUI ends a flick's coast
            // at its edge, so the next tap is a tap.
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                if event.touch_phase == TouchPhase::Started {
                    this.swipe_step(&started, &actions, event, cx);
                }
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .children(shown.map(|(side, action)| {
                        let button = button(format!("{id}-action"), action, side, armed)
                            .w(px(offset.abs()))
                            .on_click(cx.listener({
                                let target = target.clone();
                                move |this, _, _, cx| {
                                    let now = Millis(this.inbox_clock(cx));
                                    this.shell.inbox.swipes.close_all(now);
                                    this.swiped(&target, action, cx);
                                }
                            }));
                        match side {
                            Side::Leading => button.left_0().justify_start(),
                            Side::Trailing => button.right_0().justify_end(),
                        }
                    }))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(offset))
                            .w_full()
                            .h_full()
                            .when(offset != 0., |front| front.bg(rgb(color::SURFACE)))
                            .child(row)
                            // A tap on an open row closes it.
                            .when(open, |front| {
                                front.child(
                                    div()
                                        .id("cover")
                                        .absolute()
                                        .inset_0()
                                        .block_mouse_except_scroll()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_swipes(cx);
                                        })),
                                )
                            }),
                    )
                    .when(moving, |layer| {
                        layer.child(
                            canvas(
                                |_, _, _| (),
                                |_, (), window, _| window.request_animation_frame(),
                            )
                            .size_0(),
                        )
                    }),
            )
            .into_any_element()
    }

    /// The list under the rows gets every later step: a row that moved or
    /// went while the finger is down does not leave the swipe half done.
    pub(in crate::shell) fn swipe_goes_on(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if event.touch_phase == TouchPhase::Started {
            return;
        }
        let Some(target) = self.shell.inbox.swiping.clone() else {
            return;
        };
        self.swipe_step(&target, &RowActions::default(), event, cx);
    }

    fn swipe_step(
        &mut self,
        target: &AgentTarget,
        actions: &RowActions<Action>,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        let step = step(event, self.inbox_now(cx));
        let state = &mut self.shell.inbox;
        state.swipes.set_reduce_motion(cx.reduce_motion());
        if step.phase == Phase::Started {
            state.swiping = Some(target.clone());
        }
        let effect = state.swipes.step(
            target,
            actions,
            SIDEBAR_WIDTH,
            LayoutDirection::LeftToRight,
            step,
        );
        match effect {
            RowEffect::None => return,
            RowEffect::Commit { row, action } => self.swiped(&row, action, cx),
            RowEffect::Redraw | RowEffect::Opened { .. } | RowEffect::Closed { .. } => {}
        }
        cx.notify();
    }

    fn swiped(&mut self, target: &AgentTarget, action: Action, cx: &mut Context<Self>) {
        if let Err(error) = self.run_agent_action(target, action, cx) {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
    }

    pub(crate) fn close_swipes(&mut self, cx: &mut Context<Self>) {
        let now = Millis(self.inbox_now(cx));
        if self.shell.inbox.swipes.close_all(now) {
            cx.notify();
        }
    }

    /// Drops the swipe of a row whose agent or connection is gone.
    pub(super) fn retain_swipes(&mut self, cx: &mut Context<Self>) {
        let column = !self.compact_active() && !self.shell.frame.sidebar_collapsed;
        let over = self.inbox_drawer_open() || self.sidebar_drawer_open();
        if !column && !self.compact_panel_open() && !over {
            // No list on screen gets the rest of a gesture.
            self.close_swipes(cx);
        }
        let mut swipes = std::mem::take(&mut self.shell.inbox.swipes);
        let gone = swipes.retain(|target| self.agent_target_current(target));
        self.shell.inbox.swipes = swipes;
        if gone {
            cx.notify();
        }
    }
}

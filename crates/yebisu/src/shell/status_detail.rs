//! What the status bar says beside the connection (docs/terminal.md, "The
//! status line"): behind its mark, or drawn by itself when it is the reason
//! why the user's last act had no effect. The compact window has the same.
use super::{
    status_bar::{StatusBarModel, status_detail, status_line},
    style::{color, metric, radius, shadow},
};
use crate::{app::Smoke, layout::STATUS_BAR_HEIGHT, palette::drawn_text};
use gpui::{
    AnyElement, Context, DispatchPhase, LongPressEvent, Role, TouchPhase, canvas, deferred, div,
    prelude::*, px, rgb,
};

/// The connection whose details a tap opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StatusDetailScope {
    selection: u64,
    generation: u64,
    connected: bool,
}

pub(super) struct Detail {
    text: String,
    scope: StatusDetailScope,
    open: bool,
    by_itself: bool,
}

impl Smoke {
    pub(super) fn status_detail_now(
        &mut self,
        model: &StatusBarModel,
        connected: bool,
    ) -> Option<Detail> {
        let scope = StatusDetailScope {
            selection: self.board.selection,
            generation: self.terminal.link.generation,
            connected,
        };
        let text = status_detail(model, &self.terminal_status());
        let opened = &mut self.shell.shortcuts.status_detail_open;
        if text.is_none() || *opened != Some(scope) {
            *opened = None;
        }
        let tapped = opened.is_some();
        let by_itself = self.says_why();
        text.map(|text| Detail {
            text,
            scope,
            open: tapped || by_itself,
            by_itself,
        })
    }

    /// The connection, and the mark when there is more to say.
    pub(super) fn status_text(
        &self,
        model: &StatusBarModel,
        detail: Option<&Detail>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let label = &model.accessibility_label;
        let line = div()
            .id("shell-status-line")
            .min_w_0()
            .flex()
            .flex_shrink(1.)
            .items_center()
            .gap_1()
            .debug_selector(|| "shell-status-line".into())
            .child(div().min_w_0().truncate().child(status_line(model)))
            .children(check_part!(
                "status_line",
                of(&self.terminal.reconnect.target, status_line(model)),
                None
            ));
        let Some(&Detail {
            scope,
            open,
            by_itself,
            ..
        }) = detail
        else {
            return line.aria_label(label.clone());
        };
        line.aria_label(format!("{label}, connection details available"))
            .role(Role::Button)
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(color::MUTED))
                    .debug_selector(|| "shell-status-detail-mark".into())
                    .child(if open { "▾" } else { "▸" })
                    .children(check_part!(
                        "status_more",
                        of(
                            &self.terminal.reconnect.target,
                            detail.map(|detail| detail.text.clone()).unwrap_or_default()
                        ),
                        None
                    )),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.close_status_detail(by_itself);
                this.shell.shortcuts.status_detail_open = (!open).then_some(scope);
                cx.notify();
            }))
            .when(open, |line| {
                // Observe the press without taking it from the terminal,
                // including a tap under the informational panel.
                line.on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                    this.close_status_detail(by_itself);
                    cx.notify();
                }))
                .child(Self::held_press(by_itself, cx))
            })
    }

    /// A touch and hold anywhere in the window. It is a press like any other,
    /// but no mouse press comes of it.
    fn held_press(by_itself: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity().downgrade();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &LongPressEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || event.phase != TouchPhase::Started {
                        return;
                    }
                    let _ = entity.update(cx, |this, cx| {
                        this.close_status_detail(by_itself);
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// The whole text over the terminal's lower edge. It takes no press: the
    /// one that closes it still reaches the terminal.
    pub(super) fn status_panel(&self, detail: Option<Detail>, width: f32) -> Option<AnyElement> {
        let Detail { text, .. } = detail.filter(|detail| detail.open)?;
        let panel = div()
            .debug_selector(|| "shell-status-detail".into())
            .absolute()
            .left(px(metric::INSET))
            .bottom(px(STATUS_BAR_HEIGHT))
            .max_w(px((width - metric::INSET * 2.).max(0.)))
            .px(px(metric::INSET))
            .py(px(metric::SMALL_INSET))
            .bg(rgb(color::RAISED))
            .rounded(px(radius::CONTROL))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .child(drawn_text("status-detail", text.clone()))
            .children(check_part!(
                "status_detail",
                of(&self.terminal.reconnect.target, text),
                None
            ));
        Some(deferred(panel).into_any_element())
    }

    /// A press is the user's next act, so it also ends a reason it closes.
    fn close_status_detail(&mut self, by_itself: bool) {
        self.shell.shortcuts.status_detail_open = None;
        if by_itself {
            self.terminal.end_reason();
        }
    }
}

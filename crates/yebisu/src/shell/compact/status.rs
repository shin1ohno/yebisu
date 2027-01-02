//! The narrow layout's status line: the connection, and beside it what a
//! finger needs while no keyboard is up.
use crate::{
    app::Smoke,
    layout::{self, STATUS_BAR_HEIGHT},
    shell::{
        fit::STATUS_GAP,
        status_bar::{StatusBarModel, chip_width, status_line},
        style::{color, metric, weight},
        text_size::text_width,
    },
};
use gpui::{AnyElement, Context, Window, div, prelude::*, px, rgb};
use yebisu_parity::key_rows::{self, Entry, Quick, quick_width};

/// The line's side padding, its dot and the gap after that.
const BESIDE: f32 = 2.0 * metric::INSET + metric::SMALL_DOT + STATUS_GAP;

impl Smoke {
    pub(super) fn render_compact_status(
        &mut self,
        width: f32,
        withdrawn: &[layout::Region],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.chrome_state();
        self.observe_disconnect(state.connected, cx);
        let model = self.current_status_bar_model(&state);
        let mods = self.render_mods_status(withdrawn, cx);
        // Issue 1168: Enter and the arrows beside the key row, which has the
        // keys that a person put on it and may be scrolled away.
        let row = &self.shell.frame.key_rows;
        let row = row.entries(key_rows::Surface::Compact, key_rows::Zone::Keys);
        let words = self.mods_words(withdrawn.len());
        let words = words.map_or(0.0, |words| STATUS_GAP + chip_width(&words));
        let whole = width - BESIDE - words - self.swipe_chip_room(true);
        // The name of the host stays whole. What gives way to it has another
        // place: Compose is in the … menu, and the arrows are on the key row if
        // nobody took them off it.
        // Enter stays, because that row may be scrolled away from it.
        let name = STATUS_GAP + text_width(&model.connection, weight::REGULAR, window);
        let enough = quick_width(&[Quick::Arrows, Quick::Enter]);
        let compose = STATUS_GAP + metric::TOUCH;
        let all = self.quick_keys_now(f32::MAX, &row, window);
        let keys = if all.is_empty() { 0.0 } else { enough };
        // While it sends a picture, the button is the only way to stop it.
        let compose_shown =
            state.connected && (self.compose_sends() || whole - compose - name >= keys);
        let room = if compose_shown {
            whole - compose
        } else {
            whole
        };
        let arrows = ["up", "down", "left", "right"].map(key_rows::catalog::id_of);
        let arrows_on_row = arrows
            .iter()
            .all(|id| id.is_some_and(|id| row.contains(&Entry::Builtin(id))));
        let least = if arrows_on_row {
            quick_width(&[Quick::Enter])
        } else {
            enough
        };
        let keys = (room - name).max(least);
        let keys = self.quick_keys_now(keys, &row, window);
        let line = match quick_width(&keys) {
            _ if !state.connected => status_line(&model),
            taken if taken > 0.0 => connected_line(&model, room - STATUS_GAP - taken, window),
            _ => connected_line(&model, room, window),
        };
        div()
            .id("shell-compact-status")
            .aria_label(model.accessibility_label)
            .h(px(STATUS_BAR_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(metric::GAP))
            .px(px(metric::INSET))
            .bg(rgb(color::SURFACE))
            .child(super::dot(if state.connected {
                color::GREEN
            } else {
                color::RED
            }))
            .child(
                div()
                    .debug_selector(|| "shell-compact-connection".into())
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(line),
            )
            .children(self.render_prefix_chip())
            .children(self.render_swipe_chip(true, cx))
            .children(mods)
            .children(compose_shown.then(|| self.compose_button(true, cx)))
            .children(self.render_quick_keys(&keys, cx))
            .into_any_element()
    }
}

/// The whole line where it fits in `room`. Elsewhere the host's name alone:
/// the green dot says that it is connected, and a line that is cut says
/// neither.
pub(super) fn connected_line(model: &StatusBarModel, room: f32, window: &Window) -> String {
    let line = status_line(model);
    if text_width(&line, weight::REGULAR, window) <= room {
        line
    } else {
        model.connection.clone()
    }
}

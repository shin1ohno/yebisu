//! What is yebisu's own around the picture: a bar with the way back, and the
//! keys a finger does not have. The bar says when the host is behind, so a
//! frozen picture never leaves the person without a way out.
use super::{RemoteSurface, SurfaceEvent};
use crate::shell::{
    style::{color, metric, radius, text, weight},
    text_size::TextPoints as _,
};
use gpui::{
    AnyElement, Context, DispatchPhase, Div, HitboxBehavior, IntoElement, MouseButton,
    ParentElement, Role, SharedString, Stateful, Styled as _, TouchDragEvent, TouchPhase, Window,
    canvas, div, prelude::*, px, relative, rgb,
};
use yebisu_scene_client::{Latch, Modifier, RowKey, Status};

pub(super) const BAR: f32 = 44.0;
const KEY: f32 = metric::TOUCH;
/// A key grows no wider than this on a wide window.
const KEY_MAX: f32 = 72.0;
const GAP: f32 = 4.0;
const PAD: f32 = 8.0;

const CLOSE: &str = "Close";

/// Keys that are down for as long as the finger is.
pub(super) const HELD: [RowKey; 7] = [
    RowKey::Escape,
    RowKey::Tab,
    RowKey::Enter,
    RowKey::Left,
    RowKey::Up,
    RowKey::Down,
    RowKey::Right,
];
const MODIFIERS: [Modifier; 4] = [
    Modifier::Shift,
    Modifier::Ctrl,
    Modifier::Alt,
    Modifier::Cmd,
];
/// Paste and the keyboard.
const BUTTONS: usize = 2;
const KEYS: usize = HELD.len() + MODIFIERS.len() + BUTTONS;

fn per_line(width: f32) -> usize {
    let fits = (width - 2.0 * PAD + GAP) / (KEY + GAP);
    (fits.max(1.0) as usize).min(KEYS)
}

/// The height of the key row in a window this wide: as many lines as it takes
/// for every key to be large enough for a finger.
pub(super) fn row_height(width: f32) -> f32 {
    let lines = KEYS.div_ceil(per_line(width));
    lines as f32 * (KEY + GAP) + GAP
}

fn face(key: RowKey) -> (&'static str, &'static str) {
    match key {
        RowKey::Escape => ("esc", "Escape"),
        RowKey::Tab => ("tab", "Tab"),
        RowKey::Enter => ("return", "Return"),
        RowKey::Left => ("←", "Left arrow"),
        RowKey::Up => ("↑", "Up arrow"),
        RowKey::Down => ("↓", "Down arrow"),
        RowKey::Right => ("→", "Right arrow"),
    }
}

fn modifier_face(modifier: Modifier) -> (&'static str, &'static str) {
    match modifier {
        Modifier::Shift => ("shift", "Shift"),
        Modifier::Ctrl => ("ctrl", "Control"),
        Modifier::Alt => ("opt", "Option"),
        Modifier::Cmd => ("cmd", "Command"),
    }
}

fn latch_label(name: &str, latch: Latch) -> SharedString {
    match latch {
        Latch::Off => name.to_owned(),
        Latch::Armed => format!("{name}, on for the next key"),
        Latch::Locked => format!("{name}, locked"),
    }
    .into()
}

/// A key without what it does.
fn key(id: &'static str, title: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .role(Role::Button)
        .aria_label(label)
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .min_w(px(KEY))
        .max_w(px(KEY_MAX))
        .h(px(KEY))
        .rounded(px(radius::CONTROL))
        .bg(rgb(color::RAISED))
        .text_color(rgb(color::TEXT))
        .text_points(text::SECONDARY)
        .child(title)
}

impl RemoteSurface {
    /// The state in few words; the notice has the whole sentence.
    fn state_word(&self) -> (&'static str, u32) {
        if self.broken {
            return ("Not connected", color::RED);
        }
        match self.status {
            Status::Online if self.notice.said.is_some() => ("Window stopped", color::YELLOW),
            Status::Online if self.screen.is_live() => ("Connected", color::GREEN),
            Status::Connecting | Status::Online => ("Connecting", color::YELLOW),
            Status::Stalled { .. } => ("Waiting for the host", color::YELLOW),
            Status::Waiting { .. } => ("Connection lost", color::YELLOW),
            Status::Failed(_) => ("Not connected", color::RED),
            Status::Paused => ("Paused", color::SLATE),
        }
    }

    pub(super) fn render_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let around = self.around;
        let (word, dot) = self.state_word();
        // The host's words, so cut and cleaned, and after yebisu's own name of the
        // host: that is the only sign of whose window this is.
        let title = self.screen.title().map(super::notice::shortened);
        div()
            .id("remote-bar")
            .debug_selector(|| "remote-bar".into())
            .occlude()
            .absolute()
            .top(px(around.safe_area.top))
            .left(px(around.safe_area.left))
            .right(px(around.safe_area.right))
            .h(px(BAR))
            .pl(px(around.leading.max(PAD)))
            .pr(px(around.trailing.max(PAD)))
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .bg(rgb(color::SURFACE))
            .border_b_1()
            .border_color(rgb(color::RAISED))
            .child(
                crate::settings_sheet::button("remote-close", CLOSE, true)
                    .relative()
                    .flex()
                    .items_center()
                    .py_0()
                    .h(px(BAR))
                    .border_0()
                    .text_color(rgb(color::ACCENT))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SurfaceEvent::Close)))
                    .children(crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_CLOSE, CLOSE)),
            )
            .child(
                div()
                    .debug_selector(|| "remote-host".into())
                    .flex_shrink_0()
                    .max_w(relative(0.5))
                    .truncate()
                    .text_points(text::NAME)
                    .font_weight(weight::SEMIBOLD)
                    .child(self.host.clone()),
            )
            .child(
                div()
                    .debug_selector(|| "remote-title".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .children(title),
            )
            .child(
                div()
                    .size(px(metric::SMALL_DOT))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(dot)),
            )
            .child(
                div()
                    .flex_none()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(word),
            )
            .children(self.gallery_button(cx))
            .into_any_element()
    }

    pub(super) fn render_key_row(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let around = self.around;
        if around.hardware_keyboard {
            return None;
        }
        let safe = around.safe_area;
        let width = f32::from(window.viewport_size().width) - safe.left - safe.right;
        let held = HELD.map(|name| self.held_key(name, cx));
        let modifiers = MODIFIERS.map(|modifier| self.modifier_key(modifier, cx));
        let paste = key("remote-key-paste", "paste", "Paste")
            .on_click(cx.listener(|this, _, _, cx| this.paste_clipboard(cx)))
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::REMOTE_KEY_PASTE,
                "Paste",
            ));
        let up = self.keys.wants_keyboard();
        let label = if up { "Hide keyboard" } else { "Show keyboard" };
        let keyboard = key("remote-key-keyboard", "⌨", label)
            .when(up, |key| {
                key.bg(rgb(color::ACCENT))
                    .text_color(rgb(color::BACKGROUND))
            })
            .on_click(cx.listener(|this, _, window, cx| this.toggle_keyboard(window, cx)))
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::REMOTE_KEY_KEYBOARD,
                label,
            ));
        let row = div()
            .id("remote-keys")
            .debug_selector(|| "remote-keys".into())
            .occlude()
            .absolute()
            .left(px(safe.left))
            .right(px(safe.right))
            .bottom(px(safe.bottom.max(around.keyboard)))
            .h(px(row_height(width)))
            .px(px(PAD))
            .py(px(GAP))
            .flex()
            .flex_wrap()
            .justify_center()
            .content_start()
            .gap(px(GAP))
            .bg(rgb(color::SURFACE))
            .children(held)
            .children(modifiers)
            .child(paste.into_any_element())
            .child(keyboard.into_any_element());
        Some(row.into_any_element())
    }

    fn modifier_key(&self, modifier: Modifier, cx: &mut Context<Self>) -> AnyElement {
        let (title, name) = modifier_face(modifier);
        let latch = self.keys.latch(modifier);
        let id = match modifier {
            Modifier::Shift => "remote-key-shift",
            Modifier::Ctrl => "remote-key-ctrl",
            Modifier::Alt => "remote-key-alt",
            Modifier::Cmd => "remote-key-cmd",
        };
        let mark = match modifier {
            Modifier::Shift => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_SHIFT, "Shift"),
            Modifier::Ctrl => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_CTRL, "Control"),
            Modifier::Alt => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_ALT, "Option"),
            Modifier::Cmd => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_CMD, "Command"),
        };
        key(id, title, latch_label(name, latch))
            .when(latch != Latch::Off, |key| {
                key.bg(rgb(color::ACCENT))
                    .text_color(rgb(color::BACKGROUND))
            })
            // Locked: a line under the word, as on the keyboard's own key.
            .when(latch == Latch::Locked, |key| key.underline())
            .on_click(cx.listener(move |this, _, _, cx| this.row_modifier(modifier, cx)))
            .children(mark)
            .into_any_element()
    }

    /// A key that is down while the finger is. It takes the touch at its start,
    /// before GPUI knows whether it is a tap.
    fn held_key(&self, name: RowKey, cx: &mut Context<Self>) -> AnyElement {
        let (title, label) = face(name);
        let id = match name {
            RowKey::Escape => "remote-key-escape",
            RowKey::Tab => "remote-key-tab",
            RowKey::Enter => "remote-key-enter",
            RowKey::Left => "remote-key-left",
            RowKey::Up => "remote-key-up",
            RowKey::Down => "remote-key-down",
            RowKey::Right => "remote-key-right",
        };
        let mark = match name {
            RowKey::Escape => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_ESCAPE, label),
            RowKey::Tab => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_TAB, label),
            RowKey::Enter => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_ENTER, label),
            RowKey::Left => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_LEFT, label),
            RowKey::Up => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_UP, label),
            RowKey::Down => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_DOWN, label),
            RowKey::Right => crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_KEY_RIGHT, label),
        };
        let owner = cx.weak_entity();
        key(id, title, label)
            .when(self.keys.is_held(name), |key| key.bg(rgb(color::SLATE)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.row_key_down(name, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.row_key_up(name, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.row_key_up(name, cx)),
            )
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble
                                || !hitbox.is_hovered_at(event.start_position, window)
                                || window.default_prevented()
                            {
                                return;
                            }
                            window.prevent_default();
                            cx.stop_propagation();
                            let on = bounds.contains(&event.position);
                            let _closed = owner.update(cx, |this, cx| match event.phase {
                                TouchPhase::Started => this.row_key_down(name, cx),
                                TouchPhase::Moved if on => {}
                                _ => this.row_key_up(name, cx),
                            });
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(mark)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "chrome_tests.rs"]
mod tests;

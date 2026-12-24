//! The terminal keys over the software keyboard (#229, #276 layout D). The
//! keyboard's accessory row or its narrowed shortcuts bar shows them
//! (`bar`); a compact window draws them in its own scrolling row
//! (`render_key_row`, canvas v20, R33). Above a docked keyboard the thin
//! pager band shows the pane pager (`render_pager_band`).

use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    input_port::wire,
    shell::style::{color, weight},
};
use gpui::{
    AnyElement, AvailableSpace, Context, Div, MouseButton, PathBuilder, Role, Stateful, Window,
    canvas, div, point, prelude::*, px, rgb,
};
use yebisu_input::{Mods, Stroke};

pub(crate) mod bar;
#[cfg(not(test))]
mod hardware;
pub(crate) mod keys;
pub(crate) mod sync;
#[cfg(not(test))]
pub(super) use hardware::hardware_keyboard_attached;
pub(crate) use keys::Action;
use keys::Key;

// KeyBand.dc.html:188–206. Compact.dc.html's key row uses the same controls.
/// The pager-only band above a docked keyboard: the pager's 44 pt touch
/// row and 4 pt above and below.
pub(super) const PAGER_HEIGHT: f32 = 52.0;
pub(crate) const ROW_HEIGHT: f32 = 56.0;
const KEY_HEIGHT: f32 = 44.0;
const WIDE_KEY: f32 = 52.0;
const ARROW_KEY: f32 = 48.0;
const GROUP_RADIUS: f32 = 14.0;
const KEY_RADIUS: f32 = 10.0;
const KEY_TEXT: f32 = 12.0;
const ROW_GAP: f32 = 8.0;
const PAGER_MIN_WIDTH: f32 = 160.0;

/// Compact layout embeds the same keys in one horizontally scrollable row.
pub(crate) fn render_key_row(
    app: &Smoke,
    pager: Option<AnyElement>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let middle = pager.map(|pager| div().flex_1().min_w(px(PAGER_MIN_WIDTH)).child(pager));
    div()
        .id("shell-key-band-row")
        .w_full()
        .min_w_0()
        .h(px(ROW_HEIGHT))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(ROW_GAP))
        .px(px(ROW_GAP))
        .overflow_x_scroll()
        // A vertical swipe does not move the band sideways.
        .restrict_scroll_to_axis()
        .child(group(app, keys::band_order().take(BAR_KEYS), cx))
        .child(middle.unwrap_or_else(|| div().flex_1().min_w_0()))
        .child(group(app, keys::band_order().skip(BAR_KEYS), cx))
        .into_any_element()
}

/// The thin band above a docked keyboard: the pane pager only, as the
/// keyboard's accessory row or bar has the keys (#229, owner 2026-11-26).
pub(super) fn render_pager_band(height: f32, pager: Option<AnyElement>) -> AnyElement {
    band_frame("shell-pager-band", height)
        .justify_center()
        .px(px(ROW_GAP))
        .children(pager.map(|pager| div().flex_1().min_w(px(PAGER_MIN_WIDTH)).child(pager)))
        .into_any_element()
}

fn band_frame(id: &'static str, height: f32) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(height))
        .flex_none()
        .w_full()
        .flex()
        .items_center()
        .overflow_hidden()
        .border_t_1()
        .border_color(rgb(color::RAISED))
        .bg(rgb(color::SURFACE))
}

/// The compact row's first group holds the row's keys; the second, the
/// menus'.
const BAR_KEYS: usize = keys::MENU_START;

fn group(app: &Smoke, keys: impl Iterator<Item = &'static Key>, cx: &mut Context<Smoke>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.0))
        .p(px(4.0))
        .rounded(px(GROUP_RADIUS))
        .bg(rgb(color::RAISED))
        .children(keys.map(|key| button(app, key, cx)))
}

fn button(app: &Smoke, key: &'static Key, cx: &mut Context<Smoke>) -> AnyElement {
    let pressed = key
        .action
        .latch()
        .is_some_and(|mods| app.input_port.core.latch().has(mods));
    let action = key.action;
    let face = div()
        .flex()
        .flex_none()
        .w(px(width(key)))
        .h(px(KEY_HEIGHT))
        .rounded(px(KEY_RADIUS))
        .items_center()
        .justify_center()
        .text_points(KEY_TEXT)
        .text_color(rgb(color::TEXT))
        .when(pressed, |button| {
            button
                .bg(rgb(color::ACCENT))
                .text_color(rgb(color::BACKGROUND))
                .font_weight(weight::SEMIBOLD)
        })
        .when_else(
            action == Action::Hide,
            |button| button.child(hide_icon()),
            |button| button.child(key.label),
        );
    let face = if action == Action::Control {
        face.relative()
            .children(crate::qa_ax::mark(crate::qa_ax::ids::KEY_BAND_CTRL, "ctrl"))
    } else {
        face
    };
    if action == Action::Hide && app.input_modal() {
        let target = bind_button(div().occlude(), key, cx);
        face.relative()
            .child(hide_above_sheet(target))
            .into_any_element()
    } else {
        bind_button(face, key, cx).into_any_element()
    }
}

/// A word gets a wide key, an arrow a slightly narrower one, a symbol a
/// square one.
fn width(key: &Key) -> f32 {
    match key.action {
        Action::Key("left" | "up" | "down" | "right") => ARROW_KEY,
        _ if key.label.chars().count() == 1 => KEY_HEIGHT,
        _ => WIDE_KEY,
    }
}

/// The band key's element and QA identifier.
pub(crate) fn band_id(key: &Key) -> String {
    format!("key-band-{}", key.name)
}

fn bind_button(button: Div, key: &'static Key, cx: &mut Context<Smoke>) -> Stateful<Div> {
    let action = key.action;
    let id = band_id(key);
    button
        .id(gpui::SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(Role::Button)
        .aria_label(key.accessibility_label)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |app, _, window, cx| {
            cx.stop_propagation();
            app.press_key_band(action, window, cx);
        }))
}

fn hide_above_sheet(target: Stateful<Div>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            // Raise only the hit target over the scrim. Respect the key row's
            // scroll clip so an offscreen Hide cannot intercept sheet input.
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.is_empty() {
                return;
            }
            let mut target = target
                .w(visible.size.width)
                .h(visible.size.height)
                .into_any_element();
            target.layout_as_root(visible.size.map(AvailableSpace::Definite), window, cx);
            window.defer_draw(target, visible.origin, 0, None);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

fn hide_icon() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, window, _| {
            let mut path = PathBuilder::stroke(px(1.5));
            let segments: &[&[(f32, f32)]] = &[
                &[
                    (3.5, 2.5),
                    (16.5, 2.5),
                    (18., 4.),
                    (18., 10.),
                    (16.5, 11.5),
                    (3.5, 11.5),
                    (2., 10.),
                    (2., 4.),
                    (3.5, 2.5),
                ],
                &[(5., 5.5), (6., 5.5)],
                &[(8., 5.5), (9., 5.5)],
                &[(11., 5.5), (12., 5.5)],
                &[(14., 5.5), (15., 5.5)],
                &[(6., 8.5), (14., 8.5)],
                &[(7., 14.), (10., 16.5), (13., 14.)],
            ];
            for segment in segments {
                if let Some((&(x, y), rest)) = segment.split_first() {
                    path.move_to(bounds.origin + point(px(x), px(y)));
                    for &(x, y) in rest {
                        path.line_to(bounds.origin + point(px(x), px(y)));
                    }
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(color::TEXT));
            }
        },
    )
    .size(px(20.0))
}

impl Smoke {
    /// A tap on a key of the band or of the keyboard's bar.
    pub(crate) fn press_key_band(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // UIKit's own field has the keyboard; its bar is not this one.
        if self.search_open() || self.rename_open() {
            return;
        }
        // Any band key ends an earlier key binding's failure reason (L57).
        self.actions.key_status = None;
        match action {
            Action::Hide => {
                self.input_port.core.clear_latch();
                let dismiss = Window::dismiss_virtual_keyboard;
                #[cfg(test)]
                let dismiss = dismissals::observe_dismissal(dismiss, cx);
                dismiss(window);
            }
            Action::Control | Action::Alt | Action::Command => {
                if let Some(mods) = action.latch() {
                    self.latch_modifier(mods, window, cx);
                }
            }
            Action::Prefix => {
                self.input_port.core.clear_latch();
                if let Some(prefix) = self.actions.host_keys.prefix_keystroke(&self.terminal) {
                    self.tap_key(&wire::stroke(&prefix), window, cx);
                }
            }
            Action::Paste => {
                self.input_port.core.clear_latch();
                self.start_paste(false, cx);
            }
            Action::Text(text) => {
                if let Some(stroke) = Stroke::from_text(text) {
                    self.tap_key(&stroke, window, cx);
                }
            }
            Action::Key(key) => {
                self.tap_key(&Stroke::new(key, Mods::NONE), window, cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod bar_tests;
#[cfg(test)]
mod dismissals;
#[cfg(test)]
mod pager_room_tests;
#[cfg(test)]
mod tests;

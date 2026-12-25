//! The terminal keys over the software keyboard (#229, #276 layout D). The
//! keyboard's accessory row or its narrowed shortcuts bar shows them
//! (`bar`); a compact window draws them in its own scrolling row
//! (`render_key_row`, canvas v20, R33). Above a docked keyboard the thin
//! pager band shows the pane pager (`render_pager_band`).

use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::style::{color, weight},
    terminal::HeldKeys,
    terminal_input::{Destination, GeneratedInput},
};
use gpui::{
    AnyElement, AvailableSpace, Context, Div, KeyDownEvent, Keystroke, Modifiers, MouseButton,
    PathBuilder, Role, Stateful, Window, canvas, div, point, prelude::*, px, rgb,
};

pub(crate) mod bar;
mod custom;
#[cfg(not(test))]
mod hardware;
mod hold;
pub(crate) mod keys;
pub(crate) mod quick;
pub(crate) mod sync;
#[cfg(not(test))]
pub(super) use hardware::hardware_keyboard_attached;
pub(crate) use keys::Action;
use yebisu_parity::key_rows;

// KeyBand.dc.html:188–206. Compact.dc.html's key row uses the same controls.
/// The pager-only band above a docked keyboard: the pager's 44 pt touch
/// row and 4 pt above and below.
pub(super) const PAGER_HEIGHT: f32 = 52.0;
pub(crate) const ROW_HEIGHT: f32 = 56.0;
const KEY_HEIGHT: f32 = 44.0;
const GROUP_RADIUS: f32 = 14.0;
const KEY_RADIUS: f32 = 10.0;
const KEY_TEXT: f32 = 12.0;
const ROW_GAP: f32 = 8.0;
const PAGER_MIN_WIDTH: f32 = 160.0;

#[derive(Debug, Default)]
pub(crate) struct State {
    destination: Option<Destination>,
    modifiers: Modifiers,
}

impl State {
    pub(crate) fn is_armed(&self) -> bool {
        self.modifiers.control
            || self.modifiers.alt
            || self.modifiers.shift
            || self.modifiers.platform
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn toggle(&mut self, action: Action, destination: Destination) {
        if self.destination.as_ref() != Some(&destination) {
            self.clear();
        }
        self.destination = Some(destination);
        match action {
            Action::Control => self.modifiers.control = !self.modifiers.control,
            Action::Alt => self.modifiers.alt = !self.modifiers.alt,
            Action::Shift => self.modifiers.shift = !self.modifiers.shift,
            Action::Command => self.modifiers.platform = !self.modifiers.platform,
            _ => {}
        }
    }

    fn pressed(&self, action: Action, destination: Option<&Destination>) -> bool {
        self.destination.as_ref() == destination
            && match action {
                Action::Control => self.modifiers.control,
                Action::Alt => self.modifiers.alt,
                Action::Shift => self.modifiers.shift,
                Action::Command => self.modifiers.platform,
                _ => false,
            }
    }

    /// The latch after a custom key's press.
    fn set(&mut self, modifiers: Modifiers, destination: Destination) {
        self.destination = Some(destination);
        self.modifiers = modifiers;
    }

    fn latched(&self, destination: &Destination) -> Modifiers {
        if self.destination.as_ref() == Some(destination) {
            self.modifiers
        } else {
            Modifiers::default()
        }
    }

    fn take(&mut self, destination: &Destination) -> Modifiers {
        let previous = std::mem::take(self);
        if previous.destination.as_ref() == Some(destination) {
            previous.modifiers
        } else {
            Modifiers::default()
        }
    }
}

/// Compact layout embeds the same keys in one horizontally scrollable row.
pub(crate) fn render_key_row(
    app: &Smoke,
    pager: Option<AnyElement>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let middle = pager.map(|pager| div().flex_1().min_w(px(PAGER_MIN_WIDTH)).child(pager));
    let view = key_rows::view(
        &app.shell.frame.key_rows,
        key_rows::Surface::Compact,
        keys::mods(app.drawn_latch()),
    );
    // The keys, then today's menus' keys; an empty group is not drawn.
    let mut groups = view.leading.into_iter();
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
        .children(groups.next().map(|keys| group(app, keys, cx)))
        .child(middle.unwrap_or_else(|| div().flex_1().min_w_0()))
        .children(groups.next().map(|keys| group(app, keys, cx)))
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

fn group(app: &Smoke, keys: Vec<bar::Item>, cx: &mut Context<Smoke>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.0))
        .p(px(4.0))
        .rounded(crate::shell::style::radius::of(GROUP_RADIUS))
        .bg(rgb(color::RAISED))
        .children(keys.into_iter().filter_map(|key| match key {
            bar::Item::Key(key) => Some(button(app, key, cx)),
            // Neither can be on the compact row, which has each arrow alone.
            bar::Item::Arrows(_) | bar::Item::More => None,
        }))
}

fn button(app: &Smoke, key: bar::Button, cx: &mut Context<Smoke>) -> AnyElement {
    let action = key.action;
    let face = div()
        .flex()
        .flex_none()
        .w(px(key.width()))
        .h(px(KEY_HEIGHT))
        .rounded(crate::shell::style::radius::of(KEY_RADIUS))
        .items_center()
        .justify_center()
        .text_points(KEY_TEXT)
        .text_color(rgb(color::TEXT))
        .when(key.selected, |button| {
            button
                .bg(rgb(color::ACCENT))
                .text_color(rgb(color::BACKGROUND))
                .font_weight(weight::SEMIBOLD)
        })
        .when_else(
            action == Action::Hide,
            |button| button.child(hide_icon()),
            |button| button.child(gpui::SharedString::from(key.label.clone())),
        );
    let face = if action == Action::Control {
        face.relative()
            .children(crate::qa_ax::mark(crate::qa_ax::ids::KEY_BAND_CTRL, "ctrl"))
    } else {
        face
    };
    if action == Action::Hide && app.input_modal() {
        let target = bind_button(div().occlude(), &key, cx);
        face.relative()
            .child(hide_above_sheet(target))
            .into_any_element()
    } else {
        bind_button(face, &key, cx).into_any_element()
    }
}

fn bind_button(button: Div, key: &bar::Button, cx: &mut Context<Smoke>) -> Stateful<Div> {
    let action = key.action;
    // The band key's element and QA identifier.
    let id = format!("key-band-{}", key.name);
    button
        .id(gpui::SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(Role::Button)
        .aria_label(gpui::SharedString::from(key.accessibility_label.clone()))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |app, _, window, cx| {
            cx.stop_propagation();
            app.press_compact_key(action, window, cx);
        }))
        .when(hold::repeats(action), |key| {
            key.child(hold::layer(action, cx))
        })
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

fn stroke(key: &str, modifiers: Modifiers) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            modifiers,
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    }
}

/// Convert an accepted UIKit commit only after the existing retirement and IME
/// handling has vetted it. A multiscalar commit stays intact.
pub(crate) fn apply_latch(
    state: &mut State,
    input: GeneratedInput,
    report_all: bool,
) -> [Option<GeneratedInput>; 2] {
    use sheprd_client::protocol::ClientPaneInputEvent::TextCommit;
    let TextCommit(text) = &input.event else {
        return [Some(input), None];
    };
    let mut chars = text.chars();
    let Some(ch) = chars.next() else {
        return [Some(input), None];
    };
    if chars.next().is_some() {
        return [Some(input), None];
    }
    let modifiers = state.take(&input.destination);
    // A committed control character spends the latch and keeps its original bytes.
    if ch.is_control() || (!modifiers.alt && !modifiers.control && !modifiers.shift) {
        return [Some(input), None];
    }
    // The terminal has no key for Shift with a character: it is a capital.
    if !modifiers.alt && !modifiers.control {
        let event = key_rows::shifted(text).map_or_else(|| input.event.clone(), TextCommit);
        return [Some(GeneratedInput { event, ..input }), None];
    }
    // With Shift too, the key is the one that a hardware press names.
    let shifted = modifiers
        .shift
        .then(|| key_rows::latched(text, keys::mods(modifiers)))
        .flatten();
    let (key, modifiers) = match &shifted {
        Some(chord) => (chord.key(), keys::modifiers(chord.mods())),
        None if ch == ' ' => ("space", modifiers),
        None => (text.as_str(), modifiers),
    };
    // An explicit Alt latch represents intent even if hardware Option types text.
    let Some(event) = crate::terminal::key_input(&stroke(key, modifiers), true) else {
        return [Some(input), None];
    };
    let mut held = HeldKeys::default();
    let press = held.press(key, event, report_all);
    let release = held.release(key).map(|event| GeneratedInput {
        destination: input.destination.clone(),
        event,
    });
    [
        Some(GeneratedInput {
            event: press,
            ..input
        }),
        release,
    ]
}

/// The key a hardware press of one committed scalar reports (herdr-uikit
/// keymap.rs), with the band's `latch`: a capital is its letter with Shift,
/// and a C0 control letter, as from Control-A, is Control and the letter.
/// None for text that no single key types.
fn typed_keystroke(text: &str, latch: Modifiers) -> Option<Keystroke> {
    let mut chars = text.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let mut modifiers = latch;
    let key = match ch {
        '\n' | '\r' => "enter".into(),
        '\t' => "tab".into(),
        '\u{1b}' => "escape".into(),
        _ if control_letter(ch) => {
            modifiers.control = true;
            char::from_u32(u32::from(ch) + 0x60)?.to_string()
        }
        _ => {
            let chord = key_rows::latched(text, keys::mods(latch))?;
            modifiers = keys::modifiers(chord.mods());
            chord.key().to_owned()
        }
    };
    Some(Keystroke {
        key,
        modifiers,
        key_char: None,
    })
}

/// U+0001 to U+001A without the ones with keys of their own (Backspace,
/// Tab, Return).
fn control_letter(ch: char) -> bool {
    matches!(ch, '\u{1}'..='\u{1a}') && !matches!(ch, '\u{8}' | '\t' | '\n' | '\r')
}

impl Smoke {
    /// Herdr prefix style for a commit without a KeyDown of its own (the
    /// software keyboard, an IME, the band's text keys). A commit is a key
    /// under the band's latch, as a control letter, or after an armed
    /// prefix; other text stays typing, because a hardware press took the
    /// prefix route before UIKit typed it. Returns whether the app took the
    /// commit; the latch is then spent.
    pub(crate) fn route_typed(
        &mut self,
        input: &GeneratedInput,
        latched: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use sheprd_client::protocol::ClientPaneInputEvent::TextCommit;
        let TextCommit(text) = &input.event else {
            return false;
        };
        let latch = if latched {
            self.shell.frame.key_band.latched(&input.destination)
        } else {
            Modifiers::default()
        };
        if latch.platform {
            // ⌘ and the letter act as a hardware ⌘ chord would. A commit no
            // single key types spends the latch and types nothing.
            self.shell.frame.key_band.clear();
            if let Some(keystroke) = typed_keystroke(text, latch) {
                self.dispatch_chord(keystroke, window, cx);
            }
            return true;
        }
        let armed = self.actions.host_keys.armed();
        if !(armed || latch.control || latch.alt || text.chars().all(control_letter)) {
            return false;
        }
        let Some(keystroke) = typed_keystroke(text, latch) else {
            // A commit ends a pending prefix as any hardware key would.
            self.actions.host_keys.clear_press();
            return false;
        };
        if !self.route_generated_key(keystroke, window, cx) {
            return false;
        }
        self.shell.frame.key_band.clear();
        true
    }

    /// Replays `keystroke` through GPUI's key dispatch, as the hardware
    /// keyboard's press of it: key bindings, Shortcut priority and the
    /// terminal decide as they do for that press. Deferred, as this runs
    /// inside an input callback or a band tap.
    fn dispatch_chord(
        &mut self,
        keystroke: Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.defer(cx, move |window, cx| {
            window.dispatch_keystroke(keystroke, cx);
        });
    }

    /// A press of a key over the keyboard, which is the focused terminal's.
    pub(crate) fn press_key_band(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.terminal_focus.is_focused(window);
        self.press_key(action, focused, window, cx);
    }

    /// A press of a key on a compact window's own row, which is there without
    /// a keyboard too. Then the terminal needs no focus, as for the quick
    /// keys beside it; only the prefix goes through the focused element.
    fn press_compact_key(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let alone = self.key_surface_now(window) == bar::Surface::None
            && action != Action::Prefix
            && self.quick_keys_usable();
        let reaches = alone || self.terminal_focus.is_focused(window);
        self.press_key(action, reaches, window, cx);
    }

    /// Does what `action` does if the press `reaches` the terminal.
    fn press_key(
        &mut self,
        action: Action,
        reaches: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A tap that began on the band before the search panel took the
        // keyboard: Hide must not become a keyboard dismissal, nor any key input.
        if self.native_field_open() {
            return;
        }
        // Any band key ends an earlier key binding's failure reason (L57).
        self.actions.key_status = None;
        if action == Action::Hide {
            self.shell.frame.key_band.clear();
            let dismiss = Window::dismiss_virtual_keyboard;
            #[cfg(test)]
            let dismiss = tests::observe_dismissal(dismiss, cx);
            dismiss(window);
            cx.notify();
            return;
        }
        if self.input_modal()
            || self.find.is_some()
            || self.find_handoff.paused
            || self.actions.palette.is_open()
        {
            return;
        }
        if !reaches || self.shell.fit.too_small.is_some() {
            return;
        }
        if action == Action::Compose {
            self.open_compose(window, cx);
            return;
        }
        self.input_transition(|app| {
            app.refresh_terminal_input();
            app.sync_handoff();
            let Some(destination) = app.terminal.input.destination.clone() else {
                return;
            };
            match action {
                Action::Control | Action::Alt | Action::Shift | Action::Command => {
                    app.shell.frame.key_band.toggle(action, destination)
                }
                Action::Prefix => {
                    app.shell.frame.key_band.clear();
                    match app.actions.host_keys.prefix_keystroke(&app.terminal) {
                        // Not through the focus: a Control-J there can be
                        // the input method's.
                        Some(prefix) if prefix.modifiers.control => {
                            app.press_chord(&prefix.key, prefix.modifiers, window, cx);
                        }
                        Some(prefix) => app.dispatch_chord(prefix, window, cx),
                        None => {}
                    }
                }
                Action::Paste => {
                    app.shell.frame.key_band.clear();
                    app.start_paste(false, cx);
                }
                Action::Text(text) => {
                    app.terminal.input.fresh_press();
                    if app.terminal.input.composition.marked.is_none()
                        && let Some(input) = app.terminal.input.commit(text)
                    {
                        app.handoff.resume_typing();
                        if !app.route_typed(&input, true, window, cx) {
                            let events = apply_latch(
                                &mut app.shell.frame.key_band,
                                input,
                                app.terminal.input.report_all,
                            );
                            for event in events.into_iter().flatten() {
                                app.send_terminal(event);
                            }
                        }
                    }
                }
                Action::Key(key) => {
                    let modifiers = app.shell.frame.key_band.take(&destination);
                    app.press_chord(key, modifiers, window, cx);
                }
                Action::Chord(key, own) => {
                    let latch = keys::mods(app.shell.frame.key_band.take(&destination));
                    let modifiers = keys::modifiers(latch.union(own));
                    app.press_chord(key, modifiers, window, cx);
                }
                Action::Custom(id) => app.press_custom_key(id, destination, window, cx),
                // Both are done above: they send nothing.
                Action::Compose | Action::Hide => {}
            }
            window.notify_text_input_changed(&app.terminal_focus);
            cx.notify();
        });
    }
}

#[cfg(test)]
pub(crate) mod bar_tests;
#[cfg(test)]
mod custom_tests;
#[cfg(test)]
mod hide_tap_tests;
#[cfg(test)]
mod hold_tests;
#[cfg(test)]
mod pager_room_tests;
#[cfg(test)]
mod quick_tests;
#[cfg(test)]
pub(crate) mod tests;

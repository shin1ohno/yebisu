//! L2a: the one-line status bar. Owner: L2a.
//! Text from other streams comes through their own functions:
//! L5 `edit_bar::paused_typing_status`, L9 `fit::status_bar_overflow`,
//! L9 `mods::mods_item`, L6 `Smoke::open_shortcuts`.
//!
//! One line: "connection · Herdr 1/2 · state" (Connected, Connecting while a
//! Herdr 2 session dials, or Disconnected), then Reconnect (disconnected
//! only), "Expand sidebar ⌘B" (sidebar hidden only), and Compose (connected
//! only) and Shortcuts at the right. A long connection name is cut with an
//! ellipsis on screen and kept whole in the accessibility label (S-8).
use super::{
    ChromeState, HerdrKind, compose_sheet,
    fit::{self, STATUS_GAP, StatusItem},
    style::{color, metric, radius, shadow, tint},
    tab_row::icons::Icon,
};
use crate::{
    app::Smoke,
    hosts::HostName,
    layout::{STATUS_BAR_HEIGHT, Size},
};
use gpui::{AnyElement, Context, Role, Window, deferred, div, prelude::*, px, rgb};
use sheprd_commands::Command;
use yebisu_parity::key_rows;

pub(crate) const SHOW_SIDEBAR: &str = "Expand sidebar";
pub(crate) const SHORTCUTS: &str = "Shortcuts";
pub(crate) const RECONNECT: &str = "Reconnect";
/// L9's optional item: a hardware keyboard is in use (Main.dc.html).
pub(crate) const HARDWARE_KEYBOARD: &str = "Hardware keyboard";

/// The bar's side padding (`px_3`, both sides) and its status dot.
const BAR_PADDING: f32 = 24.0;
const DOT_WIDTH: f32 = metric::SMALL_DOT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StatusDetailScope {
    selection: u64,
    generation: u64,
    connected: bool,
}
// Main.dc.html:185–189 and Shortcuts.dc.html:66.
const ICON_GAP: f32 = metric::TIGHT_GAP;
const SHORTCUTS_WIDTH: f32 = 104.;
const SHORTCUTS_HEIGHT: f32 = 36.;
/// The connection line at its shortest: a few characters and the ellipsis.
const MIN_LINE_WIDTH: f32 = 96.0;
/// Width per character of a 13 pt chip label, and a chip's `px_2` padding.
const CHIP_CHAR_WIDTH: f32 = 7.0;
const CHIP_PADDING: f32 = metric::SIDE;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusBarModel {
    pub(crate) connection: String,
    pub(crate) kind: HerdrKind,
    pub(crate) state: String,
    pub(crate) show_reconnect: bool,
    pub(crate) show_sidebar_hint: bool,
    /// The Compose button, while a terminal can take a message.
    pub(crate) show_compose: bool,
    /// Compose is its icon alone: the quick keys need the room of its name.
    pub(crate) compose_icon: bool,
    pub(crate) sidebar_label: String,
    pub(crate) accessibility_label: String,
}

pub(crate) fn kind_label(kind: HerdrKind) -> &'static str {
    match kind {
        HerdrKind::Herdr1 => "Herdr 1",
        HerdrKind::Herdr2 => "Herdr 2",
    }
}

/// Terminal and daemon text is untrusted: line breaks and other control
/// characters become spaces so the bar stays one line.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
pub(crate) fn status_bar_model(state: &ChromeState, connection: &str) -> StatusBarModel {
    status_bar_model_for_host(state, &HostName::new(connection))
}

fn status_bar_model_for_host(state: &ChromeState, connection: &HostName) -> StatusBarModel {
    let connection = one_line(connection.display());
    let status = if state.connected {
        "Connected"
    } else if state.connecting {
        "Connecting"
    } else {
        "Disconnected"
    };
    let kind = kind_label(state.kind);
    StatusBarModel {
        accessibility_label: format!("{connection}, {kind}, {status}"),
        connection,
        kind: state.kind,
        state: status.to_owned(),
        show_reconnect: state.offers_reconnect(),
        show_compose: state.connected,
        compose_icon: false,
        // While the width forces the rail, "Show sidebar" could not show it.
        show_sidebar_hint: state.sidebar_hidden && !state.sidebar_forced,
        sidebar_label: format!("{SHOW_SIDEBAR} ⌘B"),
    }
}

/// The terminal's own status text (`Smoke::terminal_status`: "Paste queued",
/// "Text input paused · tap terminal to type", errors) that only the retired
/// toolbar row showed (L2b). Shown after the state unless it repeats it.
pub(crate) fn status_detail(model: &StatusBarModel, detail: &str) -> Option<String> {
    let detail = one_line(detail.trim());
    (!detail.is_empty() && !detail.eq_ignore_ascii_case(&model.state)).then_some(detail)
}

pub(super) fn chip_width(label: &str) -> f32 {
    label.chars().count() as f32 * CHIP_CHAR_WIDTH + CHIP_PADDING
}

/// Items the bar moves to the details at `bar_width` (L9 order,
/// `fit::status_bar_overflow_with`): the room left beside the items that
/// always stay (status dot, the connection line at its shortest, Reconnect,
/// Mods, Show sidebar, Compose, Shortcuts) goes to the optional items, Hardware
/// keyboard first, then the M5 sections (`m5_width`, 0 with no section).
pub(crate) fn status_bar_details(
    bar_width: f32,
    model: &StatusBarModel,
    mods: Option<&str>,
    m5_width: f32,
) -> Vec<StatusItem> {
    let stay = always_shown_width(model, mods);
    fit::status_bar_overflow_with(bar_width - stay, m5_width)
}

fn compose_width(icon: bool, label: &str) -> f32 {
    if icon {
        metric::TOUCH
    } else {
        chip_width(label)
    }
}

/// The width of the items that never leave the bar, with the connection
/// line at its shortest.
fn always_shown_width(model: &StatusBarModel, mods: Option<&str>) -> f32 {
    let chips = [
        Some(SHORTCUTS),
        model.show_reconnect.then_some(RECONNECT),
        model
            .show_sidebar_hint
            .then_some(model.sidebar_label.as_str()),
        mods,
    ];
    chips
        .into_iter()
        .flatten()
        .map(|label| STATUS_GAP + chip_width(label))
        .chain(
            model
                .show_compose
                .then(|| STATUS_GAP + compose_width(model.compose_icon, compose_sheet::LABEL)),
        )
        .sum::<f32>()
        + BAR_PADDING
        + DOT_WIDTH
        + STATUS_GAP
        + MIN_LINE_WIDTH
}

/// The room for the quick keys in a compact window's status line of `width`,
/// which has the dot and the connection beside them. Compose takes half of
/// the connection's room: its name is in the menu too.
pub(super) fn compact_quick_room(width: f32, connected: bool) -> f32 {
    let beside = if connected {
        MIN_LINE_WIDTH / 2.0 + STATUS_GAP + metric::TOUCH
    } else {
        MIN_LINE_WIDTH
    };
    width - BAR_PADDING - DOT_WIDTH - 2.0 * STATUS_GAP - beside
}

/// The visible text of the bar's left side.
pub(crate) fn status_line(model: &StatusBarModel) -> String {
    format!(
        "{} · {} · {}",
        model.connection,
        kind_label(model.kind),
        model.state
    )
}

fn sidebar_label(
    terminal: &crate::terminal_view::TerminalView,
    actions: &crate::actions::Actions,
) -> String {
    match actions.first_shortcut(terminal, Command::ToggleSidebar, "⌘B") {
        Some(key) => format!("{SHOW_SIDEBAR} {key}"),
        None => SHOW_SIDEBAR.into(),
    }
}

impl Smoke {
    pub(in crate::shell) fn current_status_bar_model(&self, state: &ChromeState) -> StatusBarModel {
        let mut model = status_bar_model_for_host(
            state,
            &self.setup.host_name(&self.terminal.reconnect.target),
        );
        model.sidebar_label = sidebar_label(&self.terminal, &self.actions);
        model
    }

    /// L9: a press only a hardware keyboard sends marks one in use
    /// (`fit::watch_hardware_keys`); the software keyboard docked on screen
    /// clears it.
    fn note_hardware_keyboard(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.watch_hardware_keys(cx);
        let viewport = window.viewport_size();
        let size = Size::new(f32::from(viewport.width), f32::from(viewport.height));
        let ime = self.platform_insets(window).ime;
        let docked = fit::software_keyboard_docked(size, &ime, self.text_scale.in_force);
        if docked {
            self.shell.fit.hardware_keyboard = false;
        }
        // XCTest's text injection does not always report a printable hardware key.
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if !docked
            && std::env::var_os("YEBISU_HERDR_KEYS_QA").is_some()
            && std::env::var_os("YEBISU_HERDR_KEYS_QA_HARDWARE").is_some()
        {
            self.shell.fit.hardware_keyboard = true;
        }
    }

    pub(crate) fn render_status_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.chrome_state();
        // L9: the mod regions' 30 s fade runs on this line state.
        self.observe_disconnect(state.connected, cx);
        self.note_hardware_keyboard(window, cx);
        let mut model = self.current_status_bar_model(&state);
        let mods = self.mods_words(self.shell.frame.withdrawn);
        let layout = self.frame_layout(window);
        let software_keyboard = self.key_surface_now(window) != super::key_band::bar::Surface::None;
        // The quick keys (below) are more use than a long chip for the swipes,
        // and than the name of the button.
        let all_keys = key_rows::quick_width(&key_rows::quick_keys(f32::MAX, &[]));
        let stay = always_shown_width(&model, mods.as_deref()) + STATUS_GAP + all_keys;
        let short_chip = layout.status_bar.width - self.swipe_chip_room(false) < stay;
        let bar_width = layout.status_bar.width - self.swipe_chip_room(short_chip);
        let named = bar_width - always_shown_width(&model, mods.as_deref());
        model.compose_icon = model.show_compose && named - STATUS_GAP < all_keys;
        // In the narrowest bars that chip and Enter have no room beside
        // Shortcuts, which is Command palette in the … menu.
        let shortcuts = chip_width(SHORTCUTS);
        let enter = always_shown_width(&model, mods.as_deref()) - MIN_LINE_WIDTH - shortcuts
            + SHORTCUTS_WIDTH
            + STATUS_GAP
            + key_rows::Quick::Enter.width();
        let crowded = self.swipe_chip_room(short_chip) > 0.0
            && bar_width < enter
            && !self.quick_keys_now(f32::MAX, &[], window).is_empty();
        let bar_width = if crowded {
            bar_width + STATUS_GAP + shortcuts
        } else {
            bar_width
        };
        let available_for_sidebar = bar_width
            - BAR_PADDING
            - MIN_LINE_WIDTH
            - DOT_WIDTH
            - STATUS_GAP * 3.
            - if software_keyboard {
                chip_width("Software keyboard")
            } else {
                SHORTCUTS_WIDTH
            }
            - mods.as_deref().map_or(0., chip_width)
            - if model.show_compose {
                compose_width(model.compose_icon, self.compose_label()) + STATUS_GAP
            } else {
                0.
            };
        if self.actions.herdr_prefix && chip_width(&model.sidebar_label) > available_for_sidebar {
            model.sidebar_label = SHOW_SIDEBAR.into();
        }
        // Issue 1168: the keys for a finger while the keyboard is down. They
        // are more use then than the optional items, which give way.
        let room = bar_width - always_shown_width(&model, mods.as_deref()) - STATUS_GAP;
        // The narrowest bars: Enter before half of the connection's name, and
        // with Compose beside it, before the whole name.
        let quick_keys = [0.0, MIN_LINE_WIDTH / 2.0, MIN_LINE_WIDTH]
            .into_iter()
            .map(|more| self.quick_keys_now(room + more, &[], window))
            .find(|keys| !keys.is_empty())
            .unwrap_or_default();
        let quick_width = if quick_keys.is_empty() {
            0.0
        } else {
            key_rows::quick_width(&quick_keys) + STATUS_GAP
        };
        let details = status_bar_details(
            bar_width - quick_width,
            &model,
            mods.as_deref(),
            layout.m5.width,
        );
        let hardware_keyboard =
            self.shell.fit.hardware_keyboard && !details.contains(&StatusItem::HardwareKeyboard);
        let selection = self.selection_status(usize::MAX);
        let detail = status_detail(&model, &self.terminal_status());
        let scope = StatusDetailScope {
            selection: self.board.selection,
            generation: self.terminal.link.generation,
            connected: state.connected,
        };
        if detail.is_none() || self.shell.shortcuts.status_detail_open != Some(scope) {
            self.shell.shortcuts.status_detail_open = None;
        }
        let show_details = self.shell.shortcuts.status_detail_open.is_some();
        let shortcuts_selected = self.actions.palette.is_open();
        Some(
            div()
                .id("shell-status-bar")
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(metric::GAP))
                .px(px(metric::INSET))
                .w_full()
                .h(px(STATUS_BAR_HEIGHT))
                .bg(rgb(color::SURFACE))
                .text_color(rgb(color::TEXT))
                .child(div().flex_none().size(px(DOT_WIDTH)).rounded_full().bg(rgb(
                    if state.connected {
                        color::GREEN
                    } else if state.connecting {
                        color::YELLOW
                    } else {
                        color::RED
                    },
                )))
                .child(
                    div()
                        .id("shell-status-line")
                        .min_w_0()
                        .flex()
                        .flex_shrink(1.)
                        .items_center()
                        .gap_1()
                        .debug_selector(|| "shell-status-line".into())
                        .aria_label(if detail.is_some() {
                            format!(
                                "{}, connection details available",
                                model.accessibility_label
                            )
                        } else {
                            model.accessibility_label.clone()
                        })
                        .child(div().min_w_0().truncate().child(status_line(&model)))
                        .when(detail.is_some(), |line| {
                            line.role(Role::Button)
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(rgb(color::MUTED))
                                        .debug_selector(|| "shell-status-detail-mark".into())
                                        .child(if show_details { "▾" } else { "▸" }),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.shell.shortcuts.status_detail_open =
                                        (!show_details).then_some(scope);
                                    cx.notify();
                                }))
                        })
                        .when(show_details, |line| {
                            // Observe the press without taking it from the terminal,
                            // including a tap under the informational panel.
                            line.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                this.shell.shortcuts.status_detail_open = None;
                                cx.notify();
                            }))
                        }),
                )
                .when_some(selection, |bar, selection| {
                    bar.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(color::MUTED))
                            .debug_selector(|| "shell-selection-status".into())
                            .child(selection),
                    )
                })
                .children(self.render_prefix_chip())
                .children(self.render_swipe_chip(short_chip, cx))
                .children(self.render_key_hint())
                .when_some(detail.filter(|_| show_details), |bar, detail| {
                    bar.child(deferred(
                        div()
                            .debug_selector(|| "shell-status-detail".into())
                            .absolute()
                            .left_3()
                            .bottom(px(STATUS_BAR_HEIGHT))
                            .max_w(px((layout.status_bar.width - BAR_PADDING).max(0.)))
                            .px(px(metric::INSET))
                            .py(px(metric::SMALL_INSET))
                            .bg(rgb(color::RAISED))
                            .rounded(radius::of(radius::CONTROL))
                            .shadow(vec![shadow::POPOVER.box_shadow()])
                            .child(detail),
                    ))
                })
                .when(model.show_reconnect, |view| {
                    view.child(
                        chip("shell-status-reconnect", RECONNECT, None)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reconnect_from_chrome(cx);
                                cx.notify();
                            }))
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::STATUS_RECONNECT,
                                RECONNECT,
                            )),
                    )
                })
                .when(hardware_keyboard, |view| {
                    view.child(chip(
                        "shell-status-hardware-keyboard",
                        HARDWARE_KEYBOARD,
                        Some(Icon::Keyboard),
                    ))
                })
                .when(software_keyboard, |view| {
                    view.child(chip(
                        "shell-status-software-keyboard",
                        "Software keyboard",
                        Some(Icon::Keyboard),
                    ))
                })
                .child(div().flex_1())
                // Left of the other items, which stay where they are when
                // the keys come and go.
                .children(self.render_quick_keys(&quick_keys, cx))
                // L9: Mods sits beside Shortcuts (ModsMax.dc.html) and opens
                // the withdrawn regions' list in overlay O.
                .children(self.render_mods_status(&layout.withdrawn, cx))
                .when(model.show_sidebar_hint, |view| {
                    view.child(
                        chip(
                            "shell-status-show-sidebar",
                            model.sidebar_label.clone(),
                            None,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_sidebar();
                            cx.notify();
                        })),
                    )
                })
                .children(
                    model
                        .show_compose
                        .then(|| self.compose_button(model.compose_icon, cx)),
                )
                .when(!software_keyboard && !crowded, |view| {
                    view.child(
                        chip("shell-status-shortcuts", SHORTCUTS, Some(Icon::Keyboard))
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::PALETTE_STATUS,
                                SHORTCUTS,
                            ))
                            .w(px(SHORTCUTS_WIDTH))
                            .h(px(SHORTCUTS_HEIGHT))
                            .justify_center()
                            .px_0()
                            .rounded(radius::of(radius::CONTROL))
                            .when(shortcuts_selected, |chip| {
                                chip.bg(gpui::Rgba::from(tint::SELECTED))
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Err(e) = this.toggle_palette_from(
                                    window,
                                    cx,
                                    crate::palette::Entry::Status,
                                ) {
                                    this.terminal.live.status = e.to_string();
                                }
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        )
    }
}

fn chip(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    icon: Option<Icon>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .px(px(metric::SMALL_INSET))
        .whitespace_nowrap()
        .text_color(rgb(color::MUTED))
        .gap(px(ICON_GAP))
        .children(icon.map(Icon::muted))
        .child(label.into())
}

#[cfg(test)]
#[path = "status_bar_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "status_bar_connecting_tests.rs"]
mod connecting_tests;

#[cfg(test)]
#[path = "status_bar_masked_key_tests.rs"]
mod masked_key_tests;

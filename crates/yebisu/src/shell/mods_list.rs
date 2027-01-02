//! The Mods list: each mod of the host with a button to open or close it,
//! a switch, and why its latest view was refused; and the tab row's button
//! for each mod.
use super::{
    mod_panels::ModEntry,
    style::{color, metric, radius, text, tint},
    tab_row::icons::Icon,
};
use crate::shell::text_size::TextPoints as _;
use crate::{app::Smoke, layout::Region};
use gpui::{AnyElement, Context, Role, Stateful, div, prelude::*, px, rgb};

/// The width of a mod's button in the tab row; a longer name is cut.
pub(crate) const TAB_BUTTON_WIDTH: f32 = 96.;

/// What a mod's row says under its name.
pub(super) fn state_line(entry: &ModEntry, fits: bool) -> String {
    let dock = super::mods::region_label(Region::M2);
    match (&entry.reason, entry.off, entry.open) {
        (Some(reason), false, _) => reason.clone(),
        (Some(reason), true, _) => format!("Off · {reason}"),
        (None, true, _) => "Off".into(),
        (None, false, true) if fits => format!("Open · {dock}"),
        (None, false, true) => format!("No room beside the terminal · {dock}"),
        (None, false, false) => format!("Closed · {dock}"),
    }
}

fn button(id: (&'static str, usize), words: &'static str, label: String) -> Stateful<gpui::Div> {
    let (name, index) = id;
    div()
        .id(id)
        .debug_selector(move || format!("{name}-{index}"))
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .h(px(metric::TOUCH))
        .px(px(metric::SMALL_INSET))
        .flex()
        .items_center()
        .rounded(radius::of(radius::CONTROL))
        .text_points(text::SECONDARY)
        .text_color(rgb(color::ACCENT))
        .child(words)
}

impl Smoke {
    /// One row for each mod; `fits`: M2 has room beside the terminal.
    pub(super) fn render_mod_rows(&self, fits: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let entries = self.mod_entries().into_iter().enumerate();
        entries
            .map(|(index, entry)| self.render_mod_row(index, entry, fits, cx))
            .collect()
    }

    fn render_mod_row(
        &self,
        index: usize,
        entry: ModEntry,
        fits: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let line = state_line(&entry, fits);
        let ModEntry { id, label, off, .. } = entry;
        let verb = if entry.shown { "Close" } else { "Open" };
        let windows = self.mod_has_closed_windows(&id).then(|| {
            let id = id.clone();
            button(
                ("shell-mods-windows", index),
                "Show window",
                format!("Show the closed window of {label}"),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.reopen_mod_windows(&id, cx);
            }))
        });
        let (toggled, switched, retried) = (id.clone(), id.clone(), id);
        let (words, switch) = if off {
            ("Turn on", format!("Turn on {label}"))
        } else {
            ("Turn off", format!("Turn off {label}"))
        };
        let open = div()
            .id(("shell-mods-row", index))
            .debug_selector(move || format!("shell-mods-row-{index}"))
            .role(Role::Button)
            .aria_label(format!("{verb} {label}, {line}"))
            .flex_1()
            .min_w_0()
            .min_h(px(metric::TOUCH))
            .flex()
            .flex_col()
            .justify_center()
            .child(div().truncate().child(label.clone()))
            .child(
                div()
                    .debug_selector(move || format!("shell-mods-state-{index}"))
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(line),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_mod_panel(&toggled, window, cx);
            }));
        let retry = entry.skipped.then(|| {
            button(
                ("shell-mods-retry", index),
                "Try again",
                format!("Try {label} again"),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.retry_mod(&retried, cx);
            }))
        });
        let switch = button(("shell-mods-switch", index), words, switch).on_click(cx.listener(
            move |this, _, _, cx| {
                cx.stop_propagation();
                this.switch_mod(&switched, !off, cx);
            },
        ));
        div()
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .text_points(text::NAME)
            .child(open)
            .children(retry)
            .children(windows)
            .child(switch)
            .into_any_element()
    }

    /// The tab row's button for each mod that is on, if `room` holds them
    /// all; the Mods list has them in any case.
    pub(super) fn render_mod_buttons(&self, room: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let entries: Vec<_> = self.mod_entries().into_iter().filter(|e| !e.off).collect();
        if entries.len() as f32 * TAB_BUTTON_WIDTH > room {
            return Vec::new();
        }
        let buttons = entries.into_iter().enumerate();
        buttons
            .map(|(index, entry)| {
                let ModEntry {
                    id, label, shown, ..
                } = entry;
                let verb = if shown { "Close" } else { "Open" };
                div()
                    .id(("shell-tab-mod", index))
                    .debug_selector(move || format!("shell-tab-mod-{index}"))
                    .role(Role::Button)
                    .aria_label(format!("{verb} {label}"))
                    .flex_none()
                    .w(px(TAB_BUTTON_WIDTH))
                    .h_full()
                    .px(px(metric::SMALL_INSET))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(metric::TIGHT_GAP))
                    .text_color(rgb(if shown { color::TEXT } else { color::MUTED }))
                    .when(shown, |button| button.bg(gpui::Rgba::from(tint::SELECTED)))
                    .child(Icon::Mods.element(if shown { color::TEXT } else { color::MUTED }))
                    .child(div().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.toggle_mod_panel(&id, window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }
}

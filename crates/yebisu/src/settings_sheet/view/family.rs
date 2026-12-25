//! The terminal font's family chooser: one row that opens a list over the
//! page. The list is anchored to the row and drawn after the page, so opening
//! it moves nothing and scrolls nothing.
use super::{button, choice_row};
use crate::{
    app::Smoke,
    settings::font::TerminalFont,
    settings_pages::fonts::TERMINAL_FAMILY,
    shell::style::{color, metric, radius, shadow, tint},
};
use gpui::{
    Anchor, AnyElement, Bounds, Context, Pixels, Rgba, Role, ScrollHandle, Size, TextSystem,
    Window, anchored, canvas, deferred, div, prelude::*, px, rgb, size,
};
use std::{cell::Cell, rc::Rc};

/// Off until an iPad showed that an installed font keeps the cell grid
/// (docs/p11-status.md, "Hidden control").
const SHOWN: bool = false;
const WIDTH: f32 = 320.;
/// Six rows and a half, so the cut one says that the list scrolls.
const HEIGHT: f32 = 6.5 * metric::TOUCH;

pub(crate) struct Picker {
    pub(crate) shown: bool,
    /// The highlighted row while the list is open.
    open: Option<usize>,
    scroll: ScrollHandle,
    /// Where the row's button was drawn last.
    control: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for Picker {
    fn default() -> Self {
        Self {
            shown: SHOWN,
            open: None,
            scroll: ScrollHandle::new(),
            control: Rc::default(),
        }
    }
}

impl Picker {
    pub(crate) fn close(&mut self) {
        self.open = None;
    }

    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

/// The families of `names` to offer: valid ones and, while the chooser is
/// shown, only those that keep the cell grid. Runs on a background thread.
pub(crate) fn offered(text: &TextSystem, mut names: Vec<String>, shown: bool) -> Vec<String> {
    if shown {
        names.push(TERMINAL_FAMILY.into());
    }
    names.retain(|family| {
        let font = TerminalFont {
            family: family.clone(),
            ..TerminalFont::default()
        };
        font.validate().is_ok() && (!shown || fixed_pitch(text, &font))
    });
    names.sort();
    names.dedup();
    names
}

fn fixed_pitch(text: &TextSystem, font: &TerminalFont) -> bool {
    let face = text.resolve_font(&font.face());
    let width = |c| {
        text.advance(face, px(100.), c)
            .map(|advance| f32::from(advance.width))
    };
    let Ok(expected) = width('M') else {
        return false;
    };
    expected > 0.
        && ['i', 'W', '0', '.']
            .into_iter()
            .all(|c| width(c).is_ok_and(|width| (width - expected).abs() < 0.01))
}

/// Whether the list opens above `control`, and the room it has there: below
/// when it fits, so that it never covers the button that closes it.
fn room(control: Bounds<Pixels>, window: &Window) -> (bool, Size<Pixels>) {
    let margin = px(metric::INLINE_GAP);
    let window = window.viewport_size();
    let below = window.height - control.bottom() - margin;
    let above = control.top() - margin;
    let up = below < px(HEIGHT) && above > below;
    let height = if up { above } else { below };
    // A row scrolled out of the window leaves no side; the list stays usable.
    let largest = (window.height - margin * 2.).max(px(0.));
    let height = height.clamp(px(metric::TOUCH).min(largest), largest);
    (up, size(window.width - margin * 2., height))
}

impl Smoke {
    pub(super) fn settings_family(
        &self,
        family: &str,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.settings_family.shown {
            return div()
                .child(format!("Family: {family} (bundled: {TERMINAL_FAMILY})"))
                .into_any_element();
        }
        let control = self.settings_family.control.clone();
        let control_bounds = control.get();
        let options = div()
            .id("settings-family-anchor")
            .relative()
            .flex_shrink_0()
            .child(
                button("settings-family", family.to_owned(), enabled)
                    .aria_expanded(self.settings_family.open.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_family_list(cx))),
            )
            .child(
                canvas(move |bounds, _, _| control.set(bounds), |_, (), _, _| ())
                    .absolute()
                    .inset_0(),
            )
            .children(self.settings_family.open.map(|row| {
                let (above, room) = room(control_bounds, window);
                div()
                    .absolute()
                    .left_0()
                    .map(|at| {
                        if above {
                            at.bottom_full()
                        } else {
                            at.top_full()
                        }
                    })
                    .child(self.family_list(family, row, (above, room), cx))
            }));
        choice_row("Family", None, options).into_any_element()
    }

    fn family_list(
        &self,
        family: &str,
        highlighted: usize,
        (above, room): (bool, Size<Pixels>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let control = self.settings_family.control.clone();
        let mut list = div()
            .id("settings-family-list")
            .debug_selector(|| "settings-family-list".into())
            .role(Role::ListBox)
            .aria_label("Font family")
            .w(px(WIDTH).min(room.width))
            .max_h(px(HEIGHT).min(room.height))
            .py(px(metric::MENU_PADDING))
            .overflow_y_scroll()
            .track_scroll(&self.settings_family.scroll)
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            // A press on the row's button is its own: it closes the list.
            .on_mouse_down_out(
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    if !control.get().contains(&event.position) {
                        this.settings_family.close();
                        cx.notify();
                    }
                }),
            );
        for (index, name) in self.settings_fonts.iter().enumerate() {
            let chosen = name == family;
            list = list.child(
                div()
                    .id(("settings-family-row", index))
                    .debug_selector(move || format!("settings-family-{index}"))
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(chosen)
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .h(px(metric::TOUCH))
                    .px(px(metric::SIDE))
                    .when(index == highlighted, |row| {
                        row.bg::<Rgba>(tint::SELECTED.into())
                    })
                    .when(chosen, |row| row.text_color(rgb(color::ACCENT)))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_family(index, cx))),
            );
        }
        let corner = if above {
            Anchor::BottomLeft
        } else {
            Anchor::TopLeft
        };
        let list = anchored()
            .anchor(corner)
            .snap_to_window_with_margin(px(metric::INLINE_GAP))
            .child(list);
        deferred(list).with_priority(1)
    }

    fn toggle_family_list(&mut self, cx: &mut Context<Self>) {
        let picker = &mut self.settings_family;
        picker.open = match picker.open {
            None if self.settings.is_some() && !self.settings_fonts.is_empty() => {
                let family = &self.terminal.font.family;
                let row = self.settings_fonts.iter().position(|name| name == family);
                let row = row.unwrap_or(0);
                picker.scroll.scroll_to_item(row);
                Some(row)
            }
            _ => None,
        };
        cx.notify();
    }

    fn choose_family(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settings_family.close();
        if let Some(family) = self.settings_fonts.get(index).cloned() {
            self.select_settings_font_family(family, cx);
        }
        cx.notify();
    }

    /// Up, Down, Return and Escape belong to the open list; whether it took `key`.
    pub(super) fn family_list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let picker = &mut self.settings_family;
        let Some(row) = picker.open else {
            return false;
        };
        let last = self.settings_fonts.len().saturating_sub(1);
        match key {
            "up" => picker.open = Some(row.saturating_sub(1)),
            "down" => picker.open = Some((row + 1).min(last)),
            "enter" => self.choose_family(row, cx),
            "escape" => picker.close(),
            _ => return false,
        }
        if let Some(row) = self.settings_family.open {
            self.settings_family.scroll.scroll_to_item(row);
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
#[path = "../tests/family.rs"]
pub(super) mod tests;

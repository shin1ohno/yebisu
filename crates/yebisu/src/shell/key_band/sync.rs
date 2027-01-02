//! Each frame: whether the terminal keys show, where (#276 layout D: the
//! accessory row or the narrowed shortcuts bar), and their buttons. The row's
//! and the bar's presses arrive on herdr-uikit's stream and press the same
//! keys as the compact row's taps.

use super::{
    Action,
    bar::{self, Layout, Surface},
    keys,
};
use crate::{app::Smoke, layout::Size};
use gpui::{Context, Edges, Modifiers, Pixels, Window};

/// What the last frame put on the row and the bar, and the press reader.
#[derive(Debug, Default)]
pub(crate) struct BarSync {
    last: Option<bar::Model>,
    /// The last layout chosen, kept while no keyboard shows (`bar::layout`).
    layout: Option<Layout>,
    /// Presses the row and the bar delivered (qa.state).
    presses: u64,
    /// Since when a switch from the bar to the row has waited
    /// (`bar::settle`), and the timer that draws a frame when it is due.
    row_since: Option<std::time::Instant>,
    row_timer: Option<gpui::Task<()>>,
    /// The last layout changes, oldest first, with the placement, the
    /// docked inset and the window height that chose them (qa.state).
    #[cfg(any(
        all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
        test
    ))]
    changes: std::collections::VecDeque<String>,
    #[cfg(target_os = "ios")]
    reader: Option<gpui::Task<()>>,
}

impl Smoke {
    /// The keys' surface for a window of `size` with keyboard insets `ime`.
    pub(in crate::shell) fn key_surface(&self, size: Size, ime: &Edges<Pixels>) -> Surface {
        self.surface_beside(self.native_field_open(), size, ime)
    }

    /// The same for the layout. The palette takes the keys, but it lies over
    /// the terminal and must not change its size: the keyboard below it is
    /// the same one.
    pub(in crate::shell) fn laid_out_surface(&self, size: Size, ime: &Edges<Pixels>) -> Surface {
        self.surface_beside(self.search_open() || self.rename_open(), size, ime)
    }

    fn surface_beside(&self, field: bool, size: Size, ime: &Edges<Pixels>) -> Surface {
        bar::surface(
            self.shell.fit.keyboard_placement,
            crate::shell::fit::software_keyboard_docked(size, ime, self.text_scale.in_force),
            self.hardware_keyboard_attached(),
            field,
        )
    }

    pub(crate) fn key_surface_now(&self, window: &Window) -> Surface {
        let viewport = window.viewport_size();
        let size = Size::new(viewport.width.into(), viewport.height.into());
        self.key_surface(size, &self.platform_insets(window).ime)
    }

    /// The latch the band and the bar draw selected.
    fn drawn_latch(&self) -> Modifiers {
        let destination = self.terminal.input.destination.as_ref();
        let state = &self.shell.frame.key_band;
        Modifiers {
            control: state.pressed(Action::Control, destination),
            alt: state.pressed(Action::Alt, destination),
            platform: state.pressed(Action::Command, destination),
            ..Modifiers::default()
        }
    }

    /// The keys' layout for a window of `size` with keyboard insets `ime`,
    /// after `previous` (`bar::layout`).
    pub(in crate::shell) fn key_layout(
        &self,
        size: Size,
        ime: &Edges<Pixels>,
        previous: Option<Layout>,
    ) -> Option<Layout> {
        bar::layout(
            self.shell.fit.keyboard_placement,
            crate::shell::fit::software_keyboard_docked(size, ime, self.text_scale.in_force),
            size.height,
            previous,
            self.hardware_keyboard_attached(),
        )
    }

    /// Reads where the keyboard is and puts the keys on its accessory row or
    /// its bar. Runs at the start of every frame; herdr-uikit draws a frame
    /// when the keyboard's placement changes, and the keys only change with
    /// a latch, the layout or a hardware keyboard.
    pub(crate) fn sync_keyboard_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "ios")]
        {
            self.shell.fit.keyboard_placement =
                placement(herdr_uikit::keyboard_placement(window.window_handle()));
            if self.shell.frame.key_bar.reader.is_none() {
                self.shell.frame.key_bar.reader = start_reader(window, cx);
            }
        }
        // A hardware keyboard alone shows no keys. A native field (the search
        // panel's, the rename field) is first responder with its own bar, so
        // the text input's row and bar stay set for when it comes back.
        let viewport = window.viewport_size();
        let size = Size::new(viewport.width.into(), viewport.height.into());
        let wanted = self.key_layout(
            size,
            &self.platform_insets(window).ime,
            self.shell.frame.key_bar.layout,
        );
        let (layout, since) = bar::settle(
            self.shell.frame.key_bar.layout,
            wanted,
            self.shell.frame.key_bar.row_since,
            std::time::Instant::now(),
        );
        self.shell.frame.key_bar.row_since = since;
        if since.is_none() {
            self.shell.frame.key_bar.row_timer = None;
        } else if self.shell.frame.key_bar.row_timer.is_none() {
            // A frame when the wait is over, as no keyboard change may come.
            self.shell.frame.key_bar.row_timer = Some(cx.spawn(async |weak, cx| {
                cx.background_executor().timer(bar::ROW_SETTLE).await;
                weak.update(cx, |this, cx| {
                    this.shell.frame.key_bar.row_timer = None;
                    cx.notify();
                })
                .ok();
            }));
        }
        #[cfg(any(
            all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
            test
        ))]
        if layout != self.shell.frame.key_bar.layout {
            let change = format!(
                "{:?}/{}/{}->{:?}",
                self.shell.fit.keyboard_placement,
                crate::shell::fit::software_keyboard_docked(
                    size,
                    &self.platform_insets(window).ime,
                    self.text_scale.in_force,
                ),
                size.height,
                layout,
            );
            let changes = &mut self.shell.frame.key_bar.changes;
            changes.push_back(change);
            while changes.len() > 8 {
                changes.pop_front();
            }
        }
        self.shell.frame.key_bar.layout = layout.or(self.shell.frame.key_bar.layout);
        let model = bar::model(layout, self.drawn_latch());
        if self.shell.frame.key_bar.last.as_ref() == Some(&model) {
            return;
        }
        #[cfg(target_os = "ios")]
        {
            let handle = window.window_handle();
            herdr_uikit::set_keyboard_bar(handle, &bar::uikit_bar(&model));
            herdr_uikit::set_keyboard_accessory(handle, &bar::uikit_row(&model));
        }
        #[cfg(not(target_os = "ios"))]
        let _ = (&window, &cx);
        self.shell.frame.key_bar.last = Some(model);
    }

    /// A press of the keyboard bar's item `id`.
    pub(crate) fn press_bar_key(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.frame.key_bar.presses += 1;
        if let Some(key) = keys::by_id(id) {
            self.press_key_band(key.action, window, cx);
        }
    }

    /// The row's and the bar's last buttons (tests and qa.state).
    pub(crate) fn keyboard_bar_model(&self) -> Option<&bar::Model> {
        self.shell.frame.key_bar.last.as_ref()
    }

    /// qa.state's `key_bar`: whether the keys show, their layout (`row` or
    /// `bar`), the keyboard's placement, the drawn latch, the item count
    /// (the row's or the bar's) and the … menu's entry count; for #276's
    /// Simulator check also the bottom inset, the terminal's and the status
    /// bar's rectangles in window points (the terminal null while Window too
    /// small shows), the terminal's composition (its text, and whether it is
    /// marked), the text input's language, the presses the row and the bar
    /// delivered, and whether the terminal has an input destination and
    /// focus (a press needs both).
    #[cfg(any(
        all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
        test
    ))]
    pub(crate) fn qa_key_bar_field(&self, window: &Window) -> serde_json::Value {
        let surface = match self.key_surface_now(window) {
            Surface::None => "none",
            Surface::Bar => "bar",
        };
        let model = self.keyboard_bar_model();
        let layout = match model.and_then(|model| model.layout) {
            Some(Layout::Row) => Some("row"),
            Some(Layout::Bar) => Some("bar"),
            None => None,
        };
        let placement = match self.shell.fit.keyboard_placement {
            bar::Placement::Hidden => "hidden",
            bar::Placement::Docked => "docked",
            bar::Placement::Undocked => "undocked",
            bar::Placement::Floating => "floating",
        };
        let drawn = self.drawn_latch();
        let latch: Vec<&str> = [
            (drawn.control, "ctrl"),
            (drawn.alt, "alt"),
            (drawn.platform, "cmd"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        let items = model.map_or(0, |model| model.items().count());
        let menu = model.map_or(0, |model| {
            model
                .items()
                .map(|item| match item {
                    bar::Item::More(entries) => entries.len(),
                    _ => 0,
                })
                .sum::<usize>()
        });
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        let (sample, language) = (
            herdr_uikit::keyboard_placement_sample(window.window_handle()),
            herdr_uikit::text_input_language(window.window_handle()),
        );
        #[cfg(not(all(target_os = "ios", target_abi = "sim")))]
        let (sample, language): (Option<String>, Option<String>) = (None, None);
        let frame = self.frame_layout(window);
        let rect = |rect: crate::layout::Rect| [rect.x, rect.y, rect.width, rect.height];
        let composition = &self.terminal.input.composition;
        serde_json::json!({
            "surface": surface,
            "layout": layout,
            "placement": placement,
            "latch": latch,
            "items": items,
            "menu": menu,
            "sample": sample,
            "inset": f32::from(self.platform_insets(window).ime.bottom),
            "terminal": frame.terminal.rect().map(rect),
            "status_bar": rect(frame.status_bar),
            "composition": composition.text,
            "marked": composition.marked.is_some(),
            "language": language,
            "presses": self.shell.frame.key_bar.presses,
            "changes": self.shell.frame.key_bar.changes,
            "destination": self.terminal.input.destination.is_some(),
            "focused": self.terminal_focus.is_focused(window),
        })
    }
}

#[cfg(target_os = "ios")]
fn placement(placement: herdr_uikit::KeyboardPlacement) -> bar::Placement {
    use herdr_uikit::KeyboardPlacement as P;
    match placement {
        P::Hidden => bar::Placement::Hidden,
        P::Docked => bar::Placement::Docked,
        P::Undocked => bar::Placement::Undocked,
        P::Floating => bar::Placement::Floating,
    }
}

/// Reads the window's bar presses until the window closes.
#[cfg(target_os = "ios")]
fn start_reader(window: &Window, cx: &mut Context<Smoke>) -> Option<gpui::Task<()>> {
    use futures::StreamExt as _;
    let mut presses = herdr_uikit::keyboard_bar_presses(window.window_handle())?;
    Some(cx.spawn_in(window, async move |this, cx| {
        while let Some(id) = presses.next().await {
            if this
                .update_in(cx, |app, window, cx| app.press_bar_key(id, window, cx))
                .is_err()
            {
                break;
            }
        }
    }))
}

//! L5: the edit bar shown only while selecting. Owner: L5.
//!
//! While a selection pauses typing (`Handoff::blocks_input`), the bar offers
//! Copy, Copy as One Line, Quote (`edit_bar_quote.rs`), Paste, Paste image and
//! Cancel, and the status bar explains why typing is paused. Cancel ends the
//! selection and resumes typing the same way the `Select` toggle does
//! (`toggle_selection_inner`). The frame (L2a) places the bar and the status
//! text; this module owns what they contain. A touch and
//! hold, then drag, and a long press or a secondary click on a selection get
//! the bar as their one edit menu, next to the selection where iPadOS puts
//! its edit menu (`edit_bar_place.rs`).
use super::{
    ChromeState, EntryAction, EntryPoint, Place,
    style::{color, metric, radius, shadow, weight},
    tab_row::icons::Icon,
    text_size::text_width,
};
use crate::app::Smoke;
use gpui::{AnyElement, Context, Role, Window, anchored, div, prelude::*, px, rgb};

#[path = "edit_bar_place.rs"]
pub(crate) mod place;
#[path = "edit_bar_quote.rs"]
mod quote;

/// Status bar wording while typing is paused for a selection (design D5).
pub(crate) const PAUSED_TYPING_STATUS: &str = "Typing is paused until you cancel the selection";
/// Accessibility name of the Cancel button (design canvas, Selection).
pub(crate) const CANCEL_LABEL: &str = "Cancel selection and resume typing";
/// Bar height, also the minimum touch target.
pub(crate) const EDIT_BAR_HEIGHT: f32 = metric::TOUCH;

const COPY_HINT: &str = "⌘C copies";
const ELLIPSIS: char = '…';
// Estimated button widths at the design's 16 px padding, until a frame has
// measured them (`measure`). They decide whether Quote and Paste image still
// fit one row (plan v2 7.10, narrow widths). A bar that these widths fit
// keeps Paste image with larger text too, and scrolls.
const COPY_WIDTH: f32 = 64.0;
const COPY_ONE_LINE_WIDTH: f32 = 140.0;
pub(crate) const COPY_ONE_LINE_LABEL: &str = "Copy as One Line";
const QUOTE_WIDTH: f32 = 74.0;
const PASTE_WIDTH: f32 = 68.0;
const PASTE_IMAGE_WIDTH: f32 = 112.0;
// Selection.dc.html:84.
const BAR_MARGIN: f32 = metric::ROW_GAP;
const BAR_TOP: f32 = 4.0;

#[derive(Debug, Default)]
pub(crate) struct EditBarState {
    /// Width the frame offers the bar; `None` until the frame reports it.
    available_width: Option<f32>,
    /// How wide each button draws; empty until a frame measured them.
    widths: Vec<(EditBarItem, f32)>,
    /// The touch range the bar was placed next to (`place`).
    held: Option<place::HeldRange>,
    /// Every button whose click handler ran, in order (tests only).
    #[cfg(test)]
    pub(crate) pressed: Vec<EditBarItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditBarItem {
    Copy,
    CopyOneLine,
    /// The selected text goes into the compose draft as a quote.
    Quote,
    Paste,
    PasteImage,
    Cancel,
}

impl EditBarItem {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Copy => "Copy",
            Self::CopyOneLine => COPY_ONE_LINE_LABEL,
            Self::Quote => quote::LABEL,
            Self::Paste => "Paste",
            Self::PasteImage => "Paste image",
            Self::Cancel => CANCEL_LABEL,
        }
    }

    /// The product entry point the item serves; Cancel leaves Select.
    pub(crate) fn action(self) -> EntryAction {
        match self {
            Self::Copy | Self::CopyOneLine => EntryAction::Copy,
            Self::Quote => EntryAction::Compose,
            Self::Paste => EntryAction::Paste,
            Self::PasteImage => EntryAction::PasteImage,
            Self::Cancel => EntryAction::Select,
        }
    }

    fn width(self) -> f32 {
        match self {
            Self::Copy => COPY_WIDTH,
            Self::CopyOneLine => COPY_ONE_LINE_WIDTH,
            Self::Quote => QUOTE_WIDTH,
            Self::Paste => PASTE_WIDTH,
            Self::PasteImage => PASTE_IMAGE_WIDTH,
            Self::Cancel => EDIT_BAR_HEIGHT,
        }
    }
}

/// How wide each button draws now: the interface text size is a setting, and
/// the font is the device's.
fn measure(window: &Window) -> Vec<(EditBarItem, f32)> {
    [
        EditBarItem::Copy,
        EditBarItem::CopyOneLine,
        EditBarItem::Quote,
        EditBarItem::Paste,
        EditBarItem::PasteImage,
    ]
    .into_iter()
    .map(|item| {
        let label = text_width(item.label(), weight::MEDIUM, window);
        (item, label + 2. * metric::SIDE)
    })
    .collect()
}

impl EditBarState {
    /// The measured width of a button; Cancel is an icon, always as wide.
    fn width_of(&self, item: EditBarItem) -> f32 {
        let measured = self.widths.iter().find(|(measured, _)| *measured == item);
        measured.map_or_else(|| item.width(), |(_, width)| *width)
    }
}

/// The buttons the bar has for every selection; `quote::items` adds Quote.
pub(crate) fn edit_bar_items(selecting: bool) -> Vec<EditBarItem> {
    if selecting {
        vec![
            EditBarItem::Copy,
            EditBarItem::CopyOneLine,
            EditBarItem::Paste,
            EditBarItem::PasteImage,
            EditBarItem::Cancel,
        ]
    } else {
        Vec::new()
    }
}

/// The status bar text while typing is paused for a selection.
pub(crate) fn paused_typing_status(selecting: bool) -> Option<&'static str> {
    selecting.then_some(PAUSED_TYPING_STATUS)
}

/// The full status line, `Selected 7 characters · ⌘C copies · Typing is
/// paused until you cancel the selection`, cut to `max_columns` characters:
/// the copy hint goes first, then the count, and what is left ends in `…`.
/// `copy_key` is false while ⌘C goes to the program and copies nothing.
fn selection_line(selected_chars: usize, max_columns: usize, copy_key: bool) -> String {
    let unit = if selected_chars == 1 {
        "character"
    } else {
        "characters"
    };
    let count = format!("Selected {selected_chars} {unit}");
    let candidates = [
        format!("{count} · {COPY_HINT} · {PAUSED_TYPING_STATUS}"),
        format!("{count} · {PAUSED_TYPING_STATUS}"),
        PAUSED_TYPING_STATUS.to_owned(),
    ];
    for line in candidates.iter().skip(usize::from(!copy_key)) {
        if line.chars().count() <= max_columns {
            return line.clone();
        }
    }
    let keep = max_columns.saturating_sub(1);
    let mut cut: String = PAUSED_TYPING_STATUS.chars().take(keep).collect();
    if max_columns > 0 {
        cut.push(ELLIPSIS);
    }
    cut
}

#[cfg(test)]
pub(crate) fn selection_status_line(selected_chars: usize, max_columns: usize) -> String {
    selection_line(selected_chars, max_columns, true)
}

/// Buttons that fit the bar's row and buttons moved to the `…` menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditBarFit {
    pub(crate) shown: Vec<EditBarItem>,
    pub(crate) overflow: Vec<EditBarItem>,
}

#[cfg(test)]
pub(crate) fn edit_bar_fit(selecting: bool, width: f32) -> EditBarFit {
    fit(edit_bar_items(selecting), width, EditBarItem::width)
}

/// The width of a row of `items`, its margins and its rules.
fn needed(items: &[EditBarItem], width_of: impl Fn(EditBarItem) -> f32) -> f32 {
    BAR_MARGIN * 2.0
        + items.iter().map(|item| width_of(*item)).sum::<f32>()
        + metric::LINE * items.len().saturating_sub(1) as f32
}

/// One row at `width`: in a narrow bar Quote goes first, then Paste image,
/// and each is in the `…` menu then. Quote stands only in room that the other
/// buttons leave.
fn fit(items: Vec<EditBarItem>, width: f32, width_of: impl Fn(EditBarItem) -> f32) -> EditBarFit {
    let mut left_out = vec![EditBarItem::Quote, EditBarItem::PasteImage];
    let whole = needed(&edit_bar_items(true), EditBarItem::width);
    for item in [EditBarItem::PasteImage, EditBarItem::Quote] {
        let row: Vec<_> = items
            .iter()
            .filter(|shown| **shown == item || !left_out.contains(shown))
            .copied()
            .collect();
        let as_designed = item == EditBarItem::PasteImage && width >= whole;
        if as_designed || width >= needed(&row, &width_of) {
            left_out.retain(|left| *left != item);
        }
    }
    let (overflow, shown) = items.into_iter().partition(|item| left_out.contains(item));
    EditBarFit { shown, overflow }
}

/// The shared chrome actions available in the edit bar.
pub(crate) fn edit_bar_entry_points(state: &ChromeState) -> Vec<EntryPoint> {
    quote::items(state.selecting, state.quotes)
        .into_iter()
        // Both copy buttons share the same action in the entry-point model.
        .filter(|item| *item != EditBarItem::CopyOneLine)
        .map(|item| EntryPoint {
            action: item.action(),
            place: Place::EditBar,
            enabled: true,
            reason: None,
        })
        .collect()
}

impl Smoke {
    /// Typing is paused for a selection: Select mode, or a live selection
    /// that is not a passive highlight kept after typing resumed.
    pub(crate) fn is_selecting(&self) -> bool {
        self.handoff.blocks_input()
    }

    /// The frame reports the width it can give the bar (`None` clears it).
    pub(crate) fn set_edit_bar_width(&mut self, width: Option<f32>, window: &Window) {
        self.shell.edit_bar.available_width = width;
        if self.is_selecting() {
            self.shell.edit_bar.widths = measure(window);
        }
    }

    /// The status line for the selection, or `None` when typing is not paused.
    pub(crate) fn selection_status(&self, max_columns: usize) -> Option<String> {
        paused_typing_status(self.is_selecting())?;
        let chars = self
            .handoff
            .selection
            .as_ref()
            .and_then(|selection| selection.text())
            .map_or(0, |text| text.chars().count());
        let copy_key = !crate::actions::command_priority_masked(&self.terminal, &self.actions);
        Some(selection_line(chars, max_columns, copy_key))
    }

    pub(crate) fn render_edit_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let selecting = self.is_selecting();
        if !selecting || self.edit_bar_hidden_for_drag() {
            return None;
        }
        let items = quote::items(selecting, self.offers_quote());
        let items = match self.shell.edit_bar.available_width {
            Some(width) => {
                let bar = &self.shell.edit_bar;
                fit(items, width, |item| bar.width_of(item)).shown
            }
            None => items,
        };
        let origin = self.edit_bar_origin(&items);
        let available_width = self.shell.edit_bar.available_width;
        let mut bar = edit_bar_surface().when_some(available_width, |bar, width| {
            bar.max_w(px((width - BAR_MARGIN * 2.).max(0.)))
        });
        // Cancel stays in view while the others scroll.
        let (pinned, scrolled): (Vec<_>, Vec<_>) = items
            .into_iter()
            .partition(|item| *item == EditBarItem::Cancel);
        let mut row = edit_bar_row();
        for (index, item) in scrolled.into_iter().enumerate() {
            row = row.child(edit_bar_button(item, index > 0, cx));
        }
        // No text is in a fade's round corners, so the one beside Cancel has
        // the bar's corners too.
        let edge = &self.shell.edges.edit_bar;
        bar = bar.child(edge.on(row, color::RAISED, radius::EDIT_BAR));
        for item in pinned {
            bar = bar.child(edit_bar_button(item, true, cx));
        }
        Some(match origin {
            // Next to the touch range, as iPadOS places its edit menu.
            Some(origin) => anchored()
                .position(origin)
                .snap_to_window()
                .child(bar)
                .into_any_element(),
            // Over the terminal's top edge.
            None => bar
                .absolute()
                .left(px(BAR_MARGIN))
                .top(px(BAR_TOP))
                .into_any_element(),
        })
    }

    /// Cancel: clears the selection and resumes typing (`input.rs:153`).
    pub(crate) fn cancel_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_transition(|this| this.end_selection());
        self.terminal_focus.focus(window, cx);
        window.request_virtual_keyboard();
        cx.notify();
    }

    /// The state half of Cancel: the same end state as turning `Select` off
    /// (`toggle_selection_inner`), also when a selection exists without Select
    /// mode (drag or double-tap start), where toggling would turn Select on.
    pub(crate) fn end_selection(&mut self) {
        self.handoff.second_press.forget();
        self.handoff.passive_highlight = false;
        self.handoff.select_mode = false;
        self.handoff.yield_to_touch();
        self.terminal.input.detach();
        self.handoff.selection = None;
        if !self.find_handoff.paused {
            self.terminal.input.fresh_gesture();
        }
    }
}

fn edit_bar_surface() -> gpui::Stateful<gpui::Div> {
    div()
        .id("edit-bar")
        .debug_selector(|| "edit-bar".into())
        .flex()
        .bg(rgb(color::RAISED))
        .rounded(radius::of(radius::EDIT_BAR))
        .shadow(vec![shadow::EDIT_BAR.box_shadow()])
        .font_weight(weight::MEDIUM)
        .occlude()
}

/// The buttons before Cancel.
fn edit_bar_row() -> gpui::Stateful<gpui::Div> {
    div()
        .id("edit-bar-row")
        .flex()
        .min_w_0()
        .overflow_x_scroll()
        // A vertical swipe does not move the bar sideways.
        .restrict_scroll_to_axis()
}

fn edit_bar_button(item: EditBarItem, divider: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let id = match item {
        EditBarItem::Copy => "edit-bar-copy",
        EditBarItem::CopyOneLine => "edit-bar-copy-one-line",
        EditBarItem::Quote => "edit-bar-quote",
        EditBarItem::Paste => "edit-bar-paste",
        EditBarItem::PasteImage => "edit-bar-paste-image",
        EditBarItem::Cancel => "edit-bar-cancel",
    };
    let is_cancel = item == EditBarItem::Cancel;
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(item.label())
        .debug_selector(move || id.into())
        .h(px(EDIT_BAR_HEIGHT))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .text_color(rgb(color::TEXT))
        .when(divider, |button| {
            button.border_l_1().border_color(rgb(color::SEPARATOR))
        })
        .map(|button| {
            if is_cancel {
                button
                    .w(px(EDIT_BAR_HEIGHT))
                    .child(Icon::Cancel.element(color::TEXT))
            } else {
                button.px(px(metric::SIDE)).child(item.label())
            }
        })
        .children(match item {
            EditBarItem::Copy => crate::qa_ax::mark(crate::qa_ax::ids::EDIT_BAR_COPY, item.label()),
            EditBarItem::CopyOneLine => {
                crate::qa_ax::mark(crate::qa_ax::ids::EDIT_BAR_COPY_ONE_LINE, item.label())
            }
            EditBarItem::Quote => {
                crate::qa_ax::mark(crate::qa_ax::ids::EDIT_BAR_QUOTE, item.label())
            }
            EditBarItem::Paste => {
                crate::qa_ax::mark(crate::qa_ax::ids::EDIT_BAR_PASTE, item.label())
            }
            EditBarItem::PasteImage => {
                crate::qa_ax::mark(crate::qa_ax::ids::EDIT_BAR_PASTE_IMAGE, item.label())
            }
            EditBarItem::Cancel => {
                crate::qa_ax::mark(crate::qa_ax::ids::EDIT_BAR_CANCEL, item.label())
            }
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            #[cfg(test)]
            this.shell.edit_bar.pressed.push(item);
            crate::qa_ax::count(match item {
                EditBarItem::Copy => "edit_bar_copy",
                EditBarItem::CopyOneLine => "edit_bar_copy_one_line",
                EditBarItem::Quote => "edit_bar_quote",
                EditBarItem::Paste => "edit_bar_paste",
                EditBarItem::PasteImage => "edit_bar_paste_image",
                EditBarItem::Cancel => "edit_bar_cancel",
            });
            match item {
                EditBarItem::Copy => this.copy_selection(cx),
                EditBarItem::CopyOneLine => this.copy_selection_as_one_line(cx),
                EditBarItem::Quote => this.quote_selection(window, cx),
                EditBarItem::Paste => this.start_paste(false, cx),
                EditBarItem::PasteImage => this.start_paste(true, cx),
                EditBarItem::Cancel => this.cancel_selection(window, cx),
            }
            cx.notify();
        }))
        .into_any_element()
}

#[cfg(test)]
#[path = "edit_bar_tests.rs"]
mod tests;

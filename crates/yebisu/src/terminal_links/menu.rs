//! The touch card's view (`touch.rs` owns its state): the literal
//! destination, an explicit hyperlink's drawn text beside it, and Open in
//! Browser, Copy/Paste… and Cancel. It floats over the terminal near the
//! press, inside the terminal's bounds, and reserves no layout height. It is
//! a front layer: presses and scrolls on it never reach the terminal.
use super::touch::{Card, Phase, Proof};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::style::{color, metric, radius, shadow, text, weight},
};
use gpui::{
    AnyElement, Bounds, Context, Pixels, Role, Window, anchored, deferred, div, point, prelude::*,
    px, rgb,
};

/// The card's widest width and its height, which the actions and a scrolling
/// destination share.
pub(crate) const CARD_WIDTH: f32 = 380.;
pub(crate) const CARD_HEIGHT: f32 = 236.;
/// The card's distance from the terminal's edges.
const MARGIN: f32 = metric::SMALL_INSET;
/// The most of a refused destination the card draws; a proven one is at
/// most the validator's 8,192 bytes and is drawn whole.
const MAX_SHOWN: usize = 8192;

pub(crate) const OPEN_LABEL: &str = "Open in Browser";
pub(crate) const COPY_PASTE_LABEL: &str = "Copy/Paste…";
pub(crate) const CANCEL_LABEL: &str = "Cancel";
const CARD_LABEL: &str = "Link";

/// Where the card's top-left corner goes, in window coordinates: below the
/// pressed row when it fits there, else above it, so its buttons never lie
/// under the finger; then clamped inside `canvas`, the terminal's bounds.
pub(crate) fn card_origin(
    (x, y): (f32, f32),
    cell_height: f32,
    canvas: Bounds<Pixels>,
    (width, height): (f32, f32),
) -> (f32, f32) {
    let left = f32::from(canvas.origin.x) + MARGIN;
    let top = f32::from(canvas.origin.y) + MARGIN;
    let right = f32::from(canvas.origin.x + canvas.size.width) - MARGIN - width;
    let bottom = f32::from(canvas.origin.y + canvas.size.height) - MARGIN - height;
    let below = y + cell_height;
    let above = y - cell_height - height;
    let y = if below <= bottom {
        below
    } else if above >= top {
        above
    } else {
        bottom
    };
    let x = x - width / 2.;
    (x.min(right).max(left), y.min(bottom).max(top))
}

/// The card's width in a terminal `canvas_width` wide.
pub(crate) fn card_width(canvas_width: f32) -> f32 {
    CARD_WIDTH
        .min(canvas_width - MARGIN * 2.)
        .max(metric::TOUCH * 3.)
}

/// The card's height in a terminal `canvas_height` high. In a low one the
/// scrolling destination gives way, never the buttons.
pub(crate) fn card_height(canvas_height: f32) -> f32 {
    CARD_HEIGHT
        .min(canvas_height - MARGIN * 2.)
        .max(metric::TOUCH + metric::INSET * 2.)
}

/// A destination as drawn: control characters become U+FFFD, so the text
/// drawn is the text named, one visible glyph each; long refused text is cut.
fn drawn(target: &str) -> String {
    let mut shown: String = target
        .chars()
        .map(|ch| if ch.is_control() { '\u{fffd}' } else { ch })
        .collect();
    if shown.len() > MAX_SHOWN {
        let mut end = MAX_SHOWN;
        while !shown.is_char_boundary(end) {
            end -= 1;
        }
        shown.truncate(end);
        shown.push('…');
    }
    shown
}

/// The card's heading for its phase.
pub(crate) fn heading(card: &Card) -> String {
    match (&card.proof, card.phase()) {
        (Proof::Resolving, _) => "Checking where the address ends…".into(),
        (Proof::Refused(refusal), _) => refusal.reason(),
        (Proof::Proven(_), Phase::Holding) => "Lift your finger, then tap Open in Browser".into(),
        (Proof::Proven(_), _) => "Open this address in the browser?".into(),
    }
}

impl Smoke {
    /// The card, or `None` without one. Called by the frame after the edit
    /// bar; a card whose context changed goes first (`revalidate_url_card`).
    pub(crate) fn render_url_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.revalidate_url_card(window);
        let card = self.terminal.url_actions.card.clone()?;
        let canvas = self.terminal.canvas_bounds?;
        let width = card_width(f32::from(canvas.size.width));
        let height = card_height(f32::from(canvas.size.height));
        let (x, y) = card_origin(
            card.context.point,
            self.terminal.geometry.cell_height,
            canvas,
            (width, height),
        );
        crate::qa_ax::report("url_card_bounds", || {
            serde_json::json!([x.round(), y.round(), width.round(), height.round()])
        });
        let token = card.token;
        let ready = card.ready_target().is_some();
        let target = card.shown_target().map(drawn);
        let body = div()
            .id("url-card")
            .debug_selector(|| "url-card".into())
            .role(Role::Dialog)
            .aria_label(CARD_LABEL)
            .relative()
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .p(px(metric::INSET))
            .gap(px(metric::TIGHT_GAP))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .rounded(px(radius::POPOVER))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            // A press on the card but off its buttons keeps it open and
            // reaches nothing behind it.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .debug_selector(|| "url-card-heading".into())
                    .text_points(text::SECONDARY)
                    .font_weight(weight::SEMIBOLD)
                    .child(heading(&card)),
            )
            .child(
                div()
                    // Its own for every card: a card that replaces another
                    // starts at the beginning of its destination.
                    .id(("url-card-target", token))
                    .debug_selector(|| "url-card-target".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .text_points(text::SECONDARY)
                    .child(
                        div()
                            .debug_selector(|| "url-card-target-text".into())
                            .children(check_part!(
                                "link_card.address",
                                of(
                                    &self.terminal.reconnect.target,
                                    target.clone().unwrap_or_default()
                                ),
                                None
                            ))
                            .child(target.unwrap_or_default()),
                    ),
            )
            .children(card.label.as_ref().map(|label| {
                div()
                    .debug_selector(|| "url-card-label".into())
                    .text_points(text::SMALL)
                    .text_color(rgb(color::MUTED))
                    .truncate()
                    .child(format!("Link text: {}", drawn(label)))
                    .children(check_part!(
                        "link_card.label",
                        of(&self.terminal.reconnect.target, drawn(label)),
                        None
                    ))
            }))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(metric::INLINE_GAP))
                    .child(card_button(CardButton::Cancel, token, true, cx))
                    .child(card_button(CardButton::CopyPaste, token, true, cx))
                    .child(card_button(CardButton::Open, token, ready, cx)),
            )
            .children(crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD, CARD_LABEL))
            .children(check_part!("link_card", own(heading(&card)), None));
        let layer =
            crate::front_layer::front_layer(body.into_any_element(), self.front_layers.clone());
        Some(
            deferred(
                anchored()
                    .position(point(px(x), px(y)))
                    .snap_to_window()
                    .child(layer),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardButton {
    Open,
    CopyPaste,
    Cancel,
}

fn card_button(kind: CardButton, token: u64, enabled: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let (id, label) = match kind {
        CardButton::Open => ("url-card-open", OPEN_LABEL),
        CardButton::CopyPaste => ("url-card-copy-paste", COPY_PASTE_LABEL),
        CardButton::Cancel => ("url-card-cancel", CANCEL_LABEL),
    };
    check_tap!(@menu_row("link_card", label));
    // One `qa_ax::mark` call per identifier, as qa-ax-ids-check.py reads them.
    let mark = match kind {
        CardButton::Open => crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_OPEN, OPEN_LABEL),
        CardButton::CopyPaste => {
            crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_COPY_PASTE, COPY_PASTE_LABEL)
        }
        CardButton::Cancel => crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_CANCEL, CANCEL_LABEL),
    };
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .h(px(metric::TOUCH))
        .min_w(px(metric::TOUCH))
        .px(px(metric::INSET))
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .rounded(px(radius::CONTROL))
        .font_weight(weight::MEDIUM)
        .bg(rgb(if kind == CardButton::Open && enabled {
            color::SLATE
        } else {
            color::SURFACE
        }))
        .text_color(rgb(match (kind, enabled) {
            (_, false) => color::DISABLED,
            (CardButton::Open, true) => color::ACCENT,
            _ => color::TEXT,
        }))
        .child(label)
        .when(enabled, |button| {
            button.on_click(cx.listener(move |this, _, window, cx| {
                check_tap!(@picked("link_card", label));
                match kind {
                    CardButton::Open => this.url_card_open(token, window, cx),
                    CardButton::CopyPaste => this.url_card_copy_paste(token, window, cx),
                    CardButton::Cancel => this.url_card_cancel(token, cx),
                }
            }))
        })
        .children(mark)
        .children(check_part!(
            match kind {
                CardButton::Open => "link_card.open",
                CardButton::CopyPaste => "link_card.copy",
                CardButton::Cancel => "link_card.cancel",
            },
            own(label),
            enabled
        ))
        .into_any_element()
}

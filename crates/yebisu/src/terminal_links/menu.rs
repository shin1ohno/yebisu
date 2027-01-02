//! The touch card's view (`touch.rs` owns its state): the literal
//! destination, an explicit hyperlink's drawn text beside it, and Copy Link
//! (or Copy Path), Open in Browser, Cancel and Copy/Paste…. It floats over the terminal near the
//! press, inside the terminal's bounds, and reserves no layout height; for a
//! link in a mod's text it floats over the whole window, without Copy/Paste…,
//! which is the terminal's. It is
//! a front layer: presses and scrolls on it never reach the terminal.
use super::{
    Refusal,
    copy::Copies,
    file::FILE_LABEL,
    terminal::GO_LABEL,
    touch::{Card, Phase, Proof, ReadFrom},
};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::style::{color, metric, radius, shadow, text, weight},
};
use gpui::{
    AnyElement, Bounds, Context, Pixels, Role, Window, anchored, deferred, div, point, prelude::*,
    px, rgb, size,
};

/// The card's widest width and its fixed height, which the actions and a
/// scrolling destination share.
pub(crate) const CARD_WIDTH: f32 = 380.;
pub(crate) const CARD_HEIGHT: f32 = 236. + metric::TOUCH + metric::TIGHT_GAP;
/// The card's distance from the terminal's edges.
const MARGIN: f32 = metric::SMALL_INSET;
/// The most of a refused destination the card draws; a proven one is at
/// most the validator's 8,192 bytes and is drawn whole.
const MAX_SHOWN: usize = 8192;

pub(crate) const OPEN_LABEL: &str = "Open in Browser";
pub(crate) const COPY_LINK_LABEL: &str = "Copy Link";
pub(crate) const COPY_PATH_LABEL: &str = "Copy Path";
pub(crate) const PASTE_LABEL: &str = "Paste";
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

/// A destination as drawn: control and unseen characters become U+FFFD, so the text
/// drawn is the text named, one visible glyph each; long refused text is cut.
pub(crate) fn drawn(target: &str) -> String {
    let hidden = |ch: char| ch.is_control() || super::plain::unseen(ch);
    let mut shown: String = target
        .chars()
        .map(|ch| if hidden(ch) { '\u{fffd}' } else { ch })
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

/// Names the site before the user name, which may look like another site.
fn signing_in(who: super::plain::SignIn) -> String {
    /// More would push nothing away, but the card is small.
    const MOST: usize = 60;
    let host = drawn(&who.host);
    if who.user.is_empty() {
        return format!("Opens {host}, with a password");
    }
    let mut user: String = drawn(&who.user).chars().take(MOST).collect();
    if who.user.chars().count() > MOST {
        user.push('…');
    }
    format!("Opens {host}, signed in as {user}")
}

/// The card's heading for its phase.
pub(crate) fn heading(card: &Card) -> String {
    match (&card.proof, card.phase()) {
        (Proof::Terminal(_), Phase::Holding) => "Lift your finger, then tap Go to Terminal".into(),
        (Proof::Terminal(_), _) => "Go to this terminal?".into(),
        (Proof::Resolving, _) => "Checking where the address ends…".into(),
        (Proof::Refused(Refusal::Path), Phase::Holding) => {
            "Lift your finger, then tap Show File".into()
        }
        (Proof::Refused(Refusal::Path), _) => card
            .file_problem()
            .unwrap_or("Show this file of the host?")
            .into(),
        (Proof::Refused(Refusal::Credentials), phase) => match card.signs_in() {
            Some(_) if phase == Phase::Holding => {
                "Lift your finger, then tap Open in Browser".into()
            }
            Some(who) => signing_in(who),
            None => Refusal::Credentials.reason(),
        },
        (Proof::Refused(refusal), _) => refusal.reason(),
        (Proof::Proven(_), Phase::Holding) => "Lift your finger, then tap Open in Browser".into(),
        (Proof::Proven(_), _) => "Open this address in the browser?".into(),
    }
}

impl Smoke {
    /// The part of the app's window that nothing of the system covers: where
    /// the card and the address of a mod's link are drawn.
    pub(super) fn uncovered_window(&self, window: &Window) -> Bounds<Pixels> {
        let area = self.mod_window_area(window);
        Bounds::new(
            point(px(area.x), px(area.y)),
            size(px(area.width), px(area.height)),
        )
    }

    /// The card, or `None` without one. Called by the frame after the edit
    /// bar; a card whose context changed goes first (`revalidate_url_card`).
    pub(crate) fn render_url_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.revalidate_url_card(window);
        let Some(card) = self.terminal.url_actions.card.clone() else {
            return self.render_link_preview(window, cx);
        };
        let (canvas, at, line) = match &card.context {
            ReadFrom::Pane(context) => (
                self.terminal.canvas_bounds?,
                context.point,
                self.terminal.geometry.cell_height,
            ),
            ReadFrom::Mod(link) => {
                let at = (f32::from(link.at.x), f32::from(link.at.y));
                (self.uncovered_window(window), at, f32::from(link.line))
            }
        };
        let of_pane = matches!(card.context, ReadFrom::Pane(_));
        let width = card_width(f32::from(canvas.size.width));
        let (x, y) = card_origin(at, line, canvas, (width, CARD_HEIGHT));
        crate::qa_ax::report("url_card_bounds", || {
            serde_json::json!([x.round(), y.round(), width.round(), CARD_HEIGHT])
        });
        let token = card.token;
        let ready = card.ready_target().is_some();
        let target = match &card.proof {
            Proof::Terminal(address) => Some(drawn(&self.terminal.terminal_line(address))),
            _ => card.shown_target().map(drawn),
        };
        let (act, ready) = match &card.proof {
            Proof::Terminal(_) => (CardButton::Go, card.ready_terminal().is_some()),
            _ if card.names_path() => (CardButton::File, card.ready_file()),
            _ => (CardButton::Open, ready),
        };
        let copy = match card.copies() {
            Some(Copies::Path(_)) => CardButton::CopyPath,
            Some(Copies::Link(_)) => CardButton::CopyLink,
            None if card.names_path() => CardButton::CopyPath,
            None => CardButton::CopyLink,
        };
        let copies = card.copies().is_some();
        let pastes = !card.held && self.takes_paste();
        let body = div()
            .id("url-card")
            .debug_selector(|| "url-card".into())
            .role(Role::Dialog)
            .aria_label(CARD_LABEL)
            .relative()
            .w(px(width))
            .h(px(CARD_HEIGHT))
            .flex()
            .flex_col()
            .p(px(metric::INSET))
            .gap(px(metric::TIGHT_GAP))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .rounded(radius::of(radius::POPOVER))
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
                    .id("url-card-target")
                    .debug_selector(|| "url-card-target".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .text_points(text::SECONDARY)
                    .child(target.unwrap_or_default()),
            )
            .children(card.machine.as_ref().map(|machine| {
                div()
                    .debug_selector(|| "url-card-machine".into())
                    .text_points(text::SMALL)
                    .text_color(rgb(color::YELLOW))
                    .truncate()
                    .child(format!(
                        "The link names another machine: {}",
                        drawn(machine)
                    ))
            }))
            .children(card.label.as_ref().map(|label| {
                div()
                    .debug_selector(|| "url-card-label".into())
                    .text_points(text::SMALL)
                    .text_color(rgb(color::MUTED))
                    .truncate()
                    .child(format!("Link text: {}", drawn(label)))
            }))
            .child(
                card_row()
                    .child(card_button(copy, token, copies, cx))
                    .child(card_button(act, token, ready, cx)),
            )
            .child(
                card_row()
                    .child(card_button(CardButton::Cancel, token, true, cx))
                    .children(of_pane.then(|| card_button(CardButton::CopyPaste, token, true, cx)))
                    .children(of_pane.then(|| card_button(CardButton::Paste, token, pastes, cx))),
            )
            .children(crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD, CARD_LABEL));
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

/// One row of the card's buttons.
fn card_row() -> gpui::Div {
    div().flex().flex_none().gap(px(metric::INLINE_GAP))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardButton {
    Open,
    Go,
    File,
    CopyLink,
    CopyPath,
    Paste,
    CopyPaste,
    Cancel,
}

impl CardButton {
    /// The card's main action.
    fn acts(self) -> bool {
        matches!(self, Self::Open | Self::Go | Self::File)
    }
}

fn card_button(kind: CardButton, token: u64, enabled: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let (id, label) = match kind {
        CardButton::Open => ("url-card-open", OPEN_LABEL),
        CardButton::Go => ("url-card-go", GO_LABEL),
        CardButton::File => ("url-card-file", FILE_LABEL),
        CardButton::CopyLink => ("url-card-copy-link", COPY_LINK_LABEL),
        CardButton::CopyPath => ("url-card-copy-path", COPY_PATH_LABEL),
        CardButton::Paste => ("url-card-paste", PASTE_LABEL),
        CardButton::CopyPaste => ("url-card-copy-paste", COPY_PASTE_LABEL),
        CardButton::Cancel => ("url-card-cancel", CANCEL_LABEL),
    };
    // One `qa_ax::mark` call per identifier, as qa-ax-ids-check.py reads them.
    let mark = match kind {
        CardButton::Open => crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_OPEN, OPEN_LABEL),
        CardButton::Go => crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_GO, GO_LABEL),
        CardButton::File => crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_FILE, FILE_LABEL),
        CardButton::CopyLink | CardButton::CopyPath => {
            crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_COPY, label)
        }
        CardButton::Paste => crate::qa_ax::mark(crate::qa_ax::ids::URL_CARD_PASTE, PASTE_LABEL),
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
        .rounded(radius::of(radius::CONTROL))
        .font_weight(weight::MEDIUM)
        .bg(rgb(if kind.acts() && enabled {
            color::SLATE
        } else {
            color::SURFACE
        }))
        .text_color(rgb(match (kind, enabled) {
            (_, false) => color::DISABLED,
            (kind, true) if kind.acts() => color::ACCENT,
            _ => color::TEXT,
        }))
        .child(label)
        .when(enabled, |button| {
            button.on_click(cx.listener(move |this, _, window, cx| match kind {
                CardButton::Open => this.url_card_open(token, window, cx),
                CardButton::Go => this.url_card_go(token, window, cx),
                CardButton::File => this.url_card_file(token, window, cx),
                CardButton::CopyLink | CardButton::CopyPath => {
                    this.url_card_copy(token, window, cx)
                }
                CardButton::Paste => this.url_card_paste(token, window, cx),
                CardButton::CopyPaste => this.url_card_copy_paste(token, window, cx),
                CardButton::Cancel => this.url_card_cancel(token, cx),
            }))
        })
        .children(mark)
        .into_any_element()
}

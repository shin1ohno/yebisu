//! What the card draws besides words: the next motion of a cycle, the marks over the
//! terminal, and the pictures that a question compares with.
use super::*;
use crate::device_check::view_model::{Drawing, Round};
use gpui::{Div, img};

/// The key of a cycle, to be read while both hands are on the keyboard.
const SIGN: f32 = 56.;
/// The same on the strip.
const SMALL_SIGN: f32 = 32.;
/// The longest side of a drawing of parts.
const DRAWING: f32 = 240.;

pub(super) fn left(round: &Round) -> String {
    format!("あと{}回", round.left)
}

/// What the cycle asks for, large, with how many are left. It fades while the app
/// sets the next one up, so nobody presses into that.
pub(super) fn round(round: &Round) -> AnyElement {
    div()
        .debug_selector(|| "device-check-round".into())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(metric::SIDE))
        .py(px(metric::SMALL_INSET))
        .rounded(px(radius::CARD))
        .bg(rgb(color::BACKGROUND))
        .children(round.by.map(muted))
        .child(sign(round, SIGN))
        .child(div().text_points(PROMPT).child(left(round)))
        .into_any_element()
}

fn sign(round: &Round, size: f32) -> Div {
    div()
        .text_points(size)
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(if round.ready {
            color::ACCENT
        } else {
            color::DISABLED
        }))
        .child(round.sign.clone())
}

/// The same in one row, where the card has no room.
pub(super) fn round_in_a_row(round: &Round) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(metric::GAP))
        .children(round.by.map(muted))
        .child(sign(round, SMALL_SIGN))
        .child(div().child(left(round)))
}

/// Marks beside the first and the last cell of a text to be selected. They are the
/// card's and not the terminal's, so nothing is printed while a finger is down; they
/// take no touch and lie on the rows beside the text.
pub(super) fn marks(app: &Smoke, [from, to]: [(u16, u16); 2]) -> Vec<AnyElement> {
    let geometry = &app.terminal.geometry;
    let (wide, high) = (geometry.cell_width, geometry.cell_height);
    if wide <= 0. || high <= 0. {
        return Vec::new();
    }
    let mark = |(row, column): (u16, u16), below: bool, label: &str| {
        let row = if below {
            f32::from(row) + 1.
        } else {
            f32::from(row) - 1.
        };
        let middle = f32::from(geometry.grid.left()) + (f32::from(column) + 0.5) * wide;
        let top = f32::from(geometry.grid.top()) + row * high;
        let selector = format!("device-check-mark-{label}");
        div()
            .debug_selector(move || selector)
            .absolute()
            .left(px(middle - MARK / 2.))
            .top(px(top))
            .w(px(MARK))
            .h(px(high))
            .flex()
            .justify_center()
            .text_size(px(high * 0.7))
            .text_color(rgb(color::ACCENT))
            .child(if below { "▲" } else { "▼" })
            .into_any_element()
    };
    if from == to {
        return vec![mark(from, false, "only")];
    }
    // Two marks that touch each other would be one.
    let apart = from.0 == to.0 && f32::from(from.1.abs_diff(to.1)) * wide > MARK;
    vec![mark(from, false, "from"), mark(to, !apart, "to")]
}
const MARK: f32 = 24.;

/// A ring around a part that the hand has to find, or the place where it was. A finger
/// goes through it, as through the marks.
pub(super) fn ring(app: &Smoke, place: [i32; 4]) -> AnyElement {
    const AIR: f32 = 4.;
    // The record counts in the iPad's points, this view in the app's.
    let [x, y, w, h] = place.map(|side| side as f32 / 100. / app.text_scale.in_force);
    div()
        .debug_selector(|| "device-check-ring".into())
        .absolute()
        .left(px(x - AIR))
        .top(px(y - AIR))
        .w(px(w + 2. * AIR))
        .h(px(h + 2. * AIR))
        .rounded(px(radius::CONTROL + AIR))
        .border_3()
        .border_color(rgb(color::ACCENT))
        .into_any_element()
}

pub(super) fn drawing(app: &Smoke, drawing: &Drawing) -> AnyElement {
    match drawing {
        Drawing::Sample => sample(app),
        Drawing::Boxes(boxes) => parts(boxes),
    }
}

/// The box, the line and the picture of the screen that P0 was tried on, with the
/// same elements (`render_screen` in app.rs).
fn sample(app: &Smoke) -> AnyElement {
    div()
        .debug_selector(|| "device-check-sample".into())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(metric::SIDE))
        .p(px(metric::INSET))
        .bg(rgb(0x2e3440))
        .text_color(rgb(0xeceff4))
        .child(
            div()
                .w_32()
                .h_16()
                .bg(rgb(0x88c0d0))
                .border_4()
                .border_color(rgb(0xa3be8c))
                .rounded_xl(),
        )
        .child(div().underline().child("見本の文字"))
        .child(img(app.image.clone()).w_16().h_16())
        .into_any_element()
}

/// Parts as they lay on the screen, smaller if they have to be. The first is the one
/// that the question compares with.
fn parts(boxes: &[[i32; 4]]) -> AnyElement {
    let point = |side: i32| side as f32 / 100.;
    let far = |at: usize| {
        let ends = boxes.iter().map(|one| point(one[at] + one[at + 2]));
        ends.fold(1., f32::max)
    };
    let (wide, high) = (far(0), far(1));
    let scale = (DRAWING / wide.max(high)).min(1.);
    div()
        .debug_selector(|| "device-check-drawing".into())
        .relative()
        .w(px(wide * scale))
        .h(px(high * scale))
        .children(boxes.iter().enumerate().map(|(index, one)| {
            let one = one.map(|side| point(side) * scale);
            div()
                .absolute()
                .left(px(one[0]))
                .top(px(one[1]))
                .w(px(one[2].max(1.)))
                .h(px(one[3].max(1.)))
                .rounded(px(3.))
                .bg(rgb(if index == 0 {
                    color::RAISED
                } else {
                    color::ACCENT
                }))
        }))
        .into_any_element()
}

//! Too-small window: the message replaces the terminal (Q1). What is typed
//! then is in `input_port/tests/terminal.rs` (D2).
use super::super::*;
use crate::layout::{self, Insets, TERMINAL_MIN_HEIGHT, TERMINAL_MIN_WIDTH};

fn layout_for(window: Size) -> layout::Layout {
    layout::compute(&layout::Input {
        window,
        insets: Insets::default(),
        pane_count: 1,
        ..layout::Input::default()
    })
}

#[test]
fn too_small_window_and_its_message() {
    // L0's verdict decides: a window that cannot hold 280×206 is too small,
    // a full iPad window is not.
    let small = too_small(layout_for(Size::new(320.0, 300.0)).terminal)
        .unwrap_or_else(|| panic!("320×300 must be too small"));
    assert_eq!(
        small.minimum,
        Size::new(TERMINAL_MIN_WIDTH, TERMINAL_MIN_HEIGHT)
    );
    assert!(too_small(layout_for(Size::new(1376.0, 1032.0)).terminal).is_none());
    assert!(too_small(layout_for(Size::new(605.0, 834.0)).terminal).is_none());
    // Every window size L0 calls too small is reported, never a rect below
    // the minimum or at or below 0.
    for width in (200..=700).step_by(20) {
        for height in (150..=500).step_by(10) {
            let fit = layout_for(Size::new(width as f32, height as f32)).terminal;
            match (fit.rect(), too_small(fit)) {
                (Some(rect), None) => {
                    assert!(rect.width >= TERMINAL_MIN_WIDTH && rect.height >= TERMINAL_MIN_HEIGHT);
                }
                (None, Some(_)) => {}
                other => panic!("{width}×{height}: {other:?}"),
            }
        }
    }
    // A Fits rect under the minimum (or 0) is still reported, not sent.
    let zero = TerminalFit::Fits(Rect::new(0.0, 0.0, 0.0, 0.0));
    assert!(too_small(zero).is_some());

    // The message says what is needed and what is left.
    let message = too_small_message(&small);
    assert!(message.contains("280 × 206"), "{message}");
    assert!(
        message.contains(&format!("{:.0} ×", small.available.width)),
        "{message}"
    );
    assert_eq!(TOO_SMALL_TITLE, "Window too small");
}

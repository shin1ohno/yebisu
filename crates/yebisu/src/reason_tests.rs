//! The reason of an act without effect (docs/terminal.md, "The status line").
use super::{REASON_CHARS, plain};
use crate::app::Smoke;
use gpui::{Entity, VisualTestContext};

#[path = "reason_tests/hosts.rs"]
mod hosts;
#[path = "reason_tests/orders.rs"]
mod orders;

/// Whether the status line draws exactly `text` by itself: nothing here
/// touches the screen.
pub(crate) fn drawn(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    text: &str,
) -> Result<(), String> {
    cx.run_until_parked();
    let status = view.read_with(cx, |this, _| this.terminal_status());
    if status != text {
        return Err(format!("the status is {status:?}"));
    }
    shows(cx, &format!("status-detail-{text}"))
        .then_some(())
        .ok_or_else(|| "the text waits for a tap".into())
}

/// `debug_bounds` takes a `'static` selector; these are made from a text.
fn shows(cx: &mut VisualTestContext, selector: &str) -> bool {
    cx.debug_bounds(selector.to_owned().leak()).is_some()
}

/// A host's words are data: one line, bounded, and nothing in them moves or
/// hides what stands beside them.
#[test]
fn a_reason_is_one_bounded_line_of_plain_text() {
    for (text, shown) in [
        ("  denied \n", "denied"),
        ("a\r\nb\tc\u{1b}[31md\u{7}\u{9b}e", "a  b c [31md  e"),
        ("safe\u{202e}gpj.exe\u{2066}", "safegpj.exe"),
        ("one\u{2028}two\u{2029}three", "one two three"),
        ("版が合いません 😀", "版が合いません 😀"),
        ("", ""),
    ] {
        assert_eq!(plain(text, REASON_CHARS), shown, "{text:?}");
    }
    let whole = "é".repeat(REASON_CHARS);
    assert_eq!(plain(&whole, REASON_CHARS), whole);
    let cut = plain(&format!("{whole}!"), REASON_CHARS);
    assert_eq!(cut, format!("{whole}…"));
}

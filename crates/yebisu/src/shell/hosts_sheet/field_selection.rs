//! UIKit selects text in a field through `setSelectedTextRange:`, which
//! GPUI forwards as `EntityInputHandler::set_selected_text_range`: the
//! software keyboard's trackpad (two fingers on the keyboard) and the
//! system's text editing gestures do, with no hardware keyboard. The
//! trait's default does nothing. The Host field (`input.rs`), the palette
//! and the find field took the call; the Name and SSH options fields
//! dropped it, so their only selection came from Command-A on a hardware
//! keyboard.
use crate::{
    hosts::mutants::{Mutant, mutated},
    input::Input,
};
use std::ops::Range;

/// Selects the UTF-16 `range` of `input`, clamped to its text and moved to
/// character boundaries, as the Host field's handler does. Returns whether
/// the selection was taken.
pub(crate) fn select(input: &mut Input, range: Range<usize>) -> bool {
    if mutated(Mutant::NoFieldSelection) {
        return false;
    }
    let start = input.byte(range.start);
    let end = input.byte(range.end.max(range.start));
    input.selected =
        input.text[..start].encode_utf16().count()..input.text[..end].encode_utf16().count();
    true
}

// mutants::with is a host-test seam (hosts/mutants.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "field_selection_tests.rs"]
mod tests;

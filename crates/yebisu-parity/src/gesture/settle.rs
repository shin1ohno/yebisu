//! Where a row rests after a sideways pan.

/// A row more than half open opens fully and any other closes. `offset` is
/// the row's scroll (0 closed, `-width` open).
pub fn settle(offset: f32, width: f32) -> f32 {
    if width > 0.0 && offset < -width / 2.0 {
        -width
    } else {
        0.0
    }
}

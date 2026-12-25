//! Counts the keyboard requests that reach GPUI: its test platform keeps its
//! own counter private to the crate.
use gpui::Window;
use std::cell::Cell;

thread_local! {
    static MADE: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn observe(request: fn(&Window)) -> impl FnOnce(&Window) {
    move |window| {
        request(window);
        MADE.set(MADE.get() + 1);
    }
}

/// The requests made on this thread since the last call.
pub(crate) fn take() -> usize {
    MADE.take()
}

//! What a gesture keeps yebisu from doing, and the call back.
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

thread_local! {
    /// What iPadOS was told: a call after this time, or none any more.
    pub(crate) static CALLED: RefCell<Vec<Option<Duration>>> = const { RefCell::new(Vec::new()) };
    /// Whether the owner lets yebisu show notifications.
    pub(crate) static ALLOWED: Cell<bool> = const { Cell::new(true) };
}

/// As in a gesture with `stay_here`, for a test outside this module.
pub(crate) fn stay_here() -> Stays {
    super::stay();
    Stays
}

pub(crate) struct Stays;
impl Drop for Stays {
    fn drop(&mut self) {
        super::lift();
    }
}

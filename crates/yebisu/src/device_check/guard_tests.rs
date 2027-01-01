//! What a gesture keeps yebisu from doing, and the call back.
use std::{cell::RefCell, time::Duration};

thread_local! {
    /// What iPadOS was told: a call after this time, or none any more.
    pub(crate) static CALLED: RefCell<Vec<Option<Duration>>> = const { RefCell::new(Vec::new()) };
}

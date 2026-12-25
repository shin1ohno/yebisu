//! Settings › Display, Pictures in Herdr 2 terminals: On, the default, reads
//! the pictures programs print (`core/pictures.rs`). Off attaches terminals
//! as before there were any, with the pinned client's own type; it is the way
//! back should the other one ever fail somebody.
use super::input_options::Field;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The stored choice: `on` is the default and is not written.
pub(crate) const PICTURES: Field = Field {
    key: "herdr2_pictures",
    off: "off",
    on: "on",
    default: true,
    get: |values| values.pictures,
    set: |values, on| values.pictures = on,
};

/// The choice as the Herdr 2 workers read it, at each attach: a terminal that
/// is attached keeps what it has.
#[derive(Clone, Debug)]
pub(crate) struct Switch(Arc<AtomicBool>);

impl Default for Switch {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(PICTURES.default)))
    }
}

impl Switch {
    pub(crate) fn on(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    pub(crate) fn set(&self, on: bool) {
        self.0.store(on, Ordering::Release);
    }
}

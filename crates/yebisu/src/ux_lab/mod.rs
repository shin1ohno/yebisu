//! The UX lab: the complete app on Linux without a display, against a
//! simulated fleet and a simulated clock (docs/ux-lab.md).
//!
//! It is an ignored test of the ordinary test binary, started by
//! `scripts/ux-lab/lab.py` with the virtual clock loaded. Ordinary tests
//! never enter it: `on()` stays false for them.
mod catchup;
mod fleet;
mod fonts;
#[allow(dead_code)]
mod goal;
mod hands;
mod host;
#[cfg(not(ux_lab_plain))]
mod pane_tests;
mod screen;
mod sight;

use sheprd_core_client::CoreBackend;
use std::sync::{Mutex, PoisonError};

/// The fleet of this process. One lab runs per process at a time.
static WORLD: Mutex<Option<host::World>> = Mutex::new(None);

/// Whether this process runs the lab rather than tests.
pub(crate) fn on() -> bool {
    world().is_some()
}

fn world() -> Option<host::World> {
    WORLD.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The lab's answer to a Herdr 2 dial, `None` outside the lab.
pub(crate) fn dial(host: &str) -> Option<crate::Result<CoreBackend>> {
    Some(world()?.dial(host))
}

/// Draws the design a job names; `null` is the design of the commit itself.
fn choose(design: &serde_json::Value) -> Result<(), serde_json::Error> {
    #[cfg(not(ux_lab_plain))]
    if !design.is_null() {
        crate::shell::design::choose(serde_json::from_value(design.clone())?);
    }
    Ok(())
}

mod tests;

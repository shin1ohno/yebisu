//! The UX lab: the complete app on Linux without a display, against a
//! simulated fleet and a simulated clock (docs/ux-lab.md).
//!
//! It is an ignored test of the ordinary test binary, started by
//! `scripts/ux-lab/lab.py` with the virtual clock loaded. Ordinary tests
//! never enter it: `on()` stays false for them.
mod agent;
mod catchup;
mod face;
mod fleet;
mod fonts;
#[allow(dead_code)]
mod goal;
mod hands;
mod host;
mod mind;
#[cfg(not(ux_lab_plain))]
mod pane_tests;
#[allow(dead_code)]
mod person;
mod screen;
mod search_panel;
mod sight;
mod tasks;
mod world;

use sheprd_core_client::CoreBackend;
use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

/// The fleet of this process. One lab runs per process at a time.
static WORLD: Mutex<Option<world::World>> = Mutex::new(None);
/// Where the app keeps its Herdr 2 layouts in this run.
static ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Whether this process runs the lab rather than tests.
pub(crate) fn on() -> bool {
    world().is_some()
}

fn world() -> Option<world::World> {
    WORLD.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The app's state folder in this run: the iPad keeps the open space and tab
/// there, so that a lost link comes back to them.
pub(crate) fn root() -> Option<PathBuf> {
    ROOT.lock().unwrap_or_else(PoisonError::into_inner).clone()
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

//! The UX lab: the complete app on Linux without a display, against a
//! simulated fleet and a simulated clock (docs/ux-lab.md).
//!
//! It is an ignored test of the ordinary test binary, started by
//! `scripts/ux-lab/lab.py` with the virtual clock loaded. Ordinary tests
//! never enter it: `on()` stays false for them.
mod fleet;
mod fonts;
#[allow(dead_code)]
mod goal;
mod hands;
mod host;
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
/// Returns every field of what is drawn now, `null` for a commit without
/// designs.
fn choose(design: &serde_json::Value) -> Result<serde_json::Value, serde_json::Error> {
    #[cfg(not(ux_lab_plain))]
    {
        // A process runs many jobs: `null` must also undo the job before.
        let design = match design {
            serde_json::Value::Null => crate::shell::design::Design::default(),
            design => serde_json::from_value(design.clone())?,
        };
        crate::shell::design::choose(design);
        return serde_json::to_value(crate::shell::design::current());
    }
    #[allow(unreachable_code)]
    match design {
        serde_json::Value::Null => Ok(serde_json::Value::Null),
        _ => Err(serde::de::Error::custom("this commit has no designs")),
    }
}

mod describe;
mod tests;

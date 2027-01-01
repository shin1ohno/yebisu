//! The UX lab: the complete app on Linux without a display, against a
//! simulated fleet and a simulated clock (docs/ux-lab.md).
//!
//! It is an ignored test of the ordinary test binary, started by
//! `scripts/ux-lab/lab.py` with the virtual clock loaded. Ordinary tests
//! never enter it: `on()` stays false for them.
mod agent;
#[cfg(not(ux_lab_plain))]
mod cards;
mod catchup;
#[cfg(not(ux_lab_plain))]
mod docked;
mod face;
#[cfg(not(ux_lab_plain))]
mod facts;
mod fleet;
mod fonts;
#[allow(dead_code)]
mod goal;
mod hands;
mod host;
#[cfg(not(ux_lab_plain))]
mod measured;
mod mind;
#[cfg(not(ux_lab_plain))]
mod pane_tests;
#[allow(dead_code)]
mod person;
mod screen;
mod search_view;
mod sight;
#[cfg(not(ux_lab_plain))]
mod switch;
mod tasks;
mod trace;
#[cfg(ux_web)]
pub(crate) mod web;
#[cfg(not(ux_lab_plain))]
mod whole;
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

/// The sounds the app played since somebody listened last.
static SOUNDS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// The app plays a sound: the lab has no speaker, but the person has ears.
#[allow(dead_code)]
pub(crate) fn sounded(name: &'static str) {
    let mut sounds = SOUNDS.lock().unwrap_or_else(PoisonError::into_inner);
    sounds.push(name);
}

/// What was heard since the last call.
#[allow(dead_code)]
fn take_sounds() -> Vec<&'static str> {
    std::mem::take(&mut *SOUNDS.lock().unwrap_or_else(PoisonError::into_inner))
}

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

/// The app writes down into `folder` what it is measured by, or ends to
/// (`crate::measure`), for a job that holds it against the record.
fn measure(screen: &mut screen::Screen, folder: Option<PathBuf>) -> crate::Result<()> {
    #[cfg(not(ux_lab_unmeasured))]
    {
        let on = folder.is_some();
        if let Some(folder) = folder {
            crate::measure::here().write_to(folder);
        }
        return screen.app(|this, _, cx| this.measure(on, cx));
    }
    #[allow(unreachable_code)]
    {
        let _ = (screen, folder);
        Err(std::io::Error::other("this commit cannot measure").into())
    }
}

mod describe;
mod tests;

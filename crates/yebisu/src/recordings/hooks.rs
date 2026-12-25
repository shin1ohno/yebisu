//! Where the app drives the recordings: its 33 ms poll and its lifecycle. The
//! rules are those of the port forwards (`forwards.rs`), whose hooks stand
//! beside these.
use super::{Host, Run};
use crate::app::Smoke;
use gpui::AppLifecyclePhase;
use std::{
    thread,
    time::{Duration, Instant},
};

/// How long the app asks to run on for the last file to reach the disk. A
/// session sees the stop within 50 ms.
const LAST_WRITES: Duration = Duration::from_secs(5);
const NAP: Duration = Duration::from_millis(20);

/// Time from the system in the background, given back when dropped.
#[cfg(target_os = "ios")]
fn borrow_time() -> Option<herdr_uikit::BackgroundTask> {
    herdr_uikit::BackgroundTask::begin("Saving recordings")
}

#[cfg(not(target_os = "ios"))]
fn borrow_time() -> Option<Box<dyn Send>> {
    None
}

impl Smoke {
    /// The poll's share: the saved hosts as they are now, the selected one, and
    /// whether somebody uses a terminal.
    pub(crate) fn poll_recordings(&mut self) {
        // Before the hosts are read there are none, which is not the same as
        // having none.
        if !self.setup.loaded {
            return;
        }
        let run = if crate::launch_restore::qa_launch() {
            Run::Off
        } else {
            self.recordings.run
        };
        let setup = &self.setup;
        let host = |target: &String| Host {
            target: target.clone(),
            name: setup.host_name(target).display().to_owned(),
        };
        let hosts: Vec<Host> = setup.hosts.iter().map(host).collect();
        let selected = self
            .terminal
            .open
            .then_some(&*self.terminal.reconnect.target);
        self.recordings.reconcile(&hosts, selected, run);
        // What is typed shows as well, so new output is the one sign of use.
        let drawn = self.terminal.live.surface.as_ref();
        let drawn = drawn.map(|surface| std::sync::Arc::as_ptr(surface) as usize);
        if drawn != self.recordings.drawn {
            self.recordings.drawn = drawn;
            if drawn.is_some() && !self.night_open() {
                self.recordings.note_use();
            }
        }
    }

    /// Called for every lifecycle phase. `connections` is the phase as the
    /// hosts' links follow it: Inactive for a Background that the system lent
    /// time for, and on a Mac.
    pub(crate) fn recordings_lifecycle(
        &mut self,
        phase: AppLifecyclePhase,
        connections: AppLifecyclePhase,
    ) {
        match (phase, connections) {
            (_, AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected) => {
                self.stop_recordings();
            }
            (_, AppLifecyclePhase::Active) => self.recordings.run = Run::On,
            // Lent time: what is connected goes on, and nothing new connects.
            (AppLifecyclePhase::Background, _) if !self.on_mac => {
                self.recordings.run = Run::Hold;
            }
            _ => return,
        }
        // At once, not at the next poll: there may be none.
        self.poll_recordings();
    }

    /// The Background grace ran out (`background_grace.rs`).
    pub(crate) fn recordings_after_grace(&mut self) {
        self.stop_recordings();
        self.poll_recordings();
    }

    fn stop_recordings(&mut self) {
        self.recordings.run = Run::Off;
        if self.recordings.is_resting() {
            return;
        }
        let Some(time) = borrow_time() else {
            return;
        };
        let resting = self.recordings.resting();
        let spawned = thread::Builder::new()
            .name("yebisu-rec-rest".into())
            .spawn(move || {
                let until = Instant::now() + LAST_WRITES;
                // The stop reaches the sessions right after this began.
                thread::sleep(NAP);
                while Instant::now() < until && !resting() {
                    thread::sleep(NAP);
                }
                drop(time);
            });
        if let Err(error) = spawned {
            tracing::warn!(kind = ?error.kind(), "no time could be held for the recordings");
        }
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "hooks_tests.rs"]
mod tests;

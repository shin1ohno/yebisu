//! The iPad's Background grace on the app (docs/p5-design.md): `grace.rs`
//! decides; this asks the system for background time, arms the grace's
//! timer and the marks that the app still runs, gives the links up at the
//! timer's end and hands a return to held links to `liveness.rs`. A Mac
//! never holds: its Background stays Inactive (`reconnect.rs`).
use crate::{
    app::Smoke,
    grace::{GRACE, Grace, Leave, Return, SEEN, Task},
    hosts::mutants::{Mutant, mutated},
    liveness::Liveness,
};
use gpui::{AppLifecyclePhase, Context};
use std::time::SystemTime;

/// The grace's state on the app, and its seams.
pub(crate) struct BackgroundGrace {
    pub(crate) state: Grace<Task>,
    /// Asks the system for background time. Host tests grant or refuse it
    /// (`grace_seams.rs`).
    pub(crate) begin: fn() -> Option<Task>,
    /// The system clock, which runs on while the device sleeps; `Instant`
    /// on Apple platforms does not (review 14). Host tests move it on.
    pub(crate) now: fn() -> SystemTime,
    /// The checks a return to held links runs.
    pub(crate) liveness: Liveness,
}

impl Default for BackgroundGrace {
    fn default() -> Self {
        Self {
            state: Grace::default(),
            begin,
            now: SystemTime::now,
            liveness: Liveness::default(),
        }
    }
}

/// No grace in host tests unless a test grants time, nor in Simulator QA
/// launches, whose cases background the app to see the links given up and
/// dialed again (`core_redial::Policy` is off there for the same reason).
fn begin() -> Option<Task> {
    if cfg!(test) || crate::launch_restore::qa_launch() {
        return None;
    }
    system_task()
}

#[cfg(target_os = "ios")]
fn system_task() -> Option<Task> {
    herdr_uikit::BackgroundTask::begin("Keeping connections").map(|task| Box::new(task) as Task)
}

#[cfg(not(target_os = "ios"))]
fn system_task() -> Option<Task> {
    None
}

/// What the grace made of a lifecycle phase.
pub(crate) struct Entered {
    /// The phase the links, port forwards and notifications follow.
    pub(crate) connections: AppLifecyclePhase,
    /// An Active that found the links held; `true` when the port forwards
    /// open again too (`Return::reopens_forwards`).
    pub(crate) held: Option<bool>,
    /// Background time to give back once the links are given up.
    pub(crate) task: Option<Task>,
}

impl Smoke {
    /// `connections` is the phase `reconnect::connection_phase` made of
    /// `phase`. An iPad's Background holds the links while the system
    /// grants background time, and then counts as Inactive.
    pub(crate) fn enter_grace(
        &mut self,
        phase: AppLifecyclePhase,
        connections: AppLifecyclePhase,
        cx: &mut Context<Self>,
    ) -> Entered {
        let mut entered = Entered {
            connections,
            held: None,
            task: None,
        };
        let now = (self.grace.now)();
        match connections {
            AppLifecyclePhase::Background => {
                match self.grace.state.background(now, self.grace.begin) {
                    Leave::Hold(generation) => {
                        crate::diagnostics::record("grace_held");
                        self.arm_grace(generation, cx);
                        entered.connections = AppLifecyclePhase::Inactive;
                    }
                    Leave::Held => entered.connections = AppLifecyclePhase::Inactive,
                    Leave::Release => {
                        if phase == AppLifecyclePhase::Background
                            && !self.terminal.reconnect.suspended
                        {
                            crate::diagnostics::record("grace_refused");
                        }
                    }
                }
            }
            AppLifecyclePhase::Disconnected => entered.task = self.grace.state.release(),
            AppLifecyclePhase::Active => {
                let back = self.grace.state.active(now);
                let code = match back {
                    Return::AsBefore => None,
                    Return::Within => Some("grace_return"),
                    Return::Late => Some("grace_return_late"),
                    Return::Stalled => Some("grace_return_stalled"),
                };
                if let Some(code) = code {
                    crate::diagnostics::record(code);
                    if mutated(Mutant::GraceRedialsAll) {
                        // As a return after Background: give everything up
                        // here, and the Active below dials it all again.
                        self.input_transition(Smoke::suspend_links);
                    } else {
                        entered.held = Some(back.reopens_forwards());
                    }
                }
            }
            AppLifecyclePhase::Inactive | AppLifecyclePhase::Foreground => {}
        }
        entered
    }

    /// The grace's timer, and a mark every [`SEEN`] that the app still
    /// runs, which tells a hold the system cut short (`Grace::seen`):
    /// detached tasks that end with the app's view; the marks end with the
    /// hold.
    fn arm_grace(&mut self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(GRACE).await;
            weak.update(cx, |this, cx| this.grace_expired(generation, cx))
                .ok();
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(SEEN).await;
                let holding = weak
                    .update(cx, |this, _| {
                        let now = (this.grace.now)();
                        this.grace.state.seen(generation, now)
                    })
                    .unwrap_or(false);
                if !holding {
                    break;
                }
            }
        })
        .detach();
    }

    /// The grace of hold `generation` ran out: the links and the
    /// notifications go as at a Background without a grace, and the port
    /// forwards close at once. A timer of an earlier hold, one after the
    /// return, or one that runs as the app comes back changes nothing
    /// (`Grace::expire`).
    fn grace_expired(&mut self, generation: u64, cx: &mut Context<Self>) {
        let Some(task) = self.grace.state.expire(generation, (self.grace.now)()) else {
            return;
        };
        if mutated(Mutant::GraceKeepsAtExpiry) {
            return;
        }
        crate::diagnostics::record("grace_expired");
        self.input_transition(|this| {
            this.notification_lifecycle(AppLifecyclePhase::Background);
            if !this.terminal.reconnect.suspended {
                this.suspend_links();
            }
        });
        self.forwards_after_grace();
        self.remote_window_after_grace(cx);
        // Given back only now that every link is given up.
        drop(task);
        cx.notify();
    }
}

// mutants::with is a host-test seam (hosts/mutants.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "background_grace_tests.rs"]
mod tests;

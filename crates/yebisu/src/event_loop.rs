//! The UI's event loop. It runs every poller when something was raised
//! (`wake.rs`) or a deadline passed, and otherwise sleeps.
//!
//! What a poller reads is either changed by another thread, which raises the
//! wake, or by the UI itself, whose handlers end in `cx.notify()`, which the
//! loop observes, or it is due at a time, which the poller's `*_deadline`
//! names. The pass every [`FALLBACK`] only bounds the harm of a producer that
//! forgot to raise. An idle app so wakes the UI thread 0.2 times a second.
use crate::{
    app::Smoke,
    wake::{self, Wake},
};
use gpui::{AsyncApp, Context, Subscription, Task, WeakEntity};
use std::{
    future::poll_fn,
    pin::Pin,
    task::Poll,
    time::{Duration, Instant},
};

/// The longest the loop sleeps.
pub(crate) const FALLBACK: Duration = Duration::from_secs(5);
/// How far apart passes are once more than [`BURST`] came together: a flood
/// of output takes at most one pass in this time, two in a 120 Hz frame.
pub(crate) const GAP: Duration = Duration::from_millis(4);
/// Passes that may follow each other at once after a quiet time. A key, the
/// draw it asked for and the answer to it stay below this, so none waits.
const BURST: u32 = 3;
/// When a poller names a time already past that its own pass did not serve,
/// it runs again after this long, the interval of the loop this replaced.
const OVERDUE: Duration = Duration::from_millis(33);

/// The loop of one `Smoke`; it ends with the view that holds it.
pub(crate) struct EventLoop {
    _task: Task<()>,
    /// `cx.notify()` raises the wake. None for the hand-driven loop of tests.
    _notified: Option<Subscription>,
    /// The one-second counter runs (`Smoke::start_ticks`).
    ticking: bool,
    #[cfg(test)]
    pub(crate) passes: u64,
}

impl EventLoop {
    /// The loop of a new view, whose wake becomes this thread's.
    ///
    /// Host tests call the pollers themselves, many between two publications
    /// of another thread, and GPUI's test scheduler refuses a task woken from
    /// another thread. So there the pollers run on the test clock, every
    /// 33 ms of it, and a raise wakes nobody; a test of the loop itself asks
    /// for it with `Smoke::drive_events`.
    pub(crate) fn start(cx: &mut Context<Smoke>) -> Self {
        #[cfg(test)]
        {
            Self::by_clock(cx)
        }
        #[cfg(not(test))]
        {
            Self::by_events(cx)
        }
    }

    fn by_events(cx: &mut Context<Smoke>) -> Self {
        let wake = Wake::default();
        wake::install(wake.clone());
        let notified = cx.observe_self({
            let wake = wake.clone();
            move |_, _| wake.raise()
        });
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        spawn_ticks(cx);
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if crate::qa_ax::input::active() {
            spawn_qa_samples(wake.clone(), cx);
        }
        Self {
            _task: cx.spawn(async move |view, cx| run(view, wake, cx).await),
            _notified: Some(notified),
            ticking: cfg!(all(target_os = "ios", target_abi = "sim")),
            #[cfg(test)]
            passes: 0,
        }
    }

    #[cfg(test)]
    fn by_clock(cx: &mut Context<Smoke>) -> Self {
        wake::install(Wake::default());
        Self {
            _task: cx.spawn(async |view, cx| {
                loop {
                    cx.background_executor().timer(OVERDUE).await;
                    if view.update(cx, Smoke::poll_all).is_err() {
                        break;
                    }
                }
            }),
            _notified: None,
            ticking: false,
            passes: 0,
        }
    }
}

/// Spaces passes: [`BURST`] at once, then one every [`GAP`].
#[derive(Default)]
pub(crate) struct Pace {
    /// When every pass so far has been paid for at one per gap.
    paid: Option<Instant>,
}

impl Pace {
    /// Counts a pass that started at `now`.
    pub(crate) fn passed(&mut self, now: Instant) {
        self.paid = Some(self.paid.map_or(now, |paid| paid.max(now)) + GAP);
    }

    /// How long the next pass still has to wait.
    pub(crate) fn wait(&self, now: Instant) -> Duration {
        self.paid.map_or(Duration::ZERO, |paid| {
            paid.saturating_duration_since(now)
                .saturating_sub(GAP * (BURST - 1))
        })
    }
}

/// The one timer the loop sleeps on. GCD cannot take a timer back, and one
/// dropped still wakes a thread when it is due. So a timer that fires sooner
/// than asked is kept (the pass it brings asks again), and the short wait of
/// `Pace` is a timer of its own.
#[derive(Default)]
struct Alarm(Option<(Instant, Pin<Box<Task<()>>>)>);

impl Alarm {
    fn set(&mut self, now: Instant, wait: Duration, cx: &AsyncApp) {
        let at = now + wait;
        if self.0.as_ref().is_none_or(|(armed, _)| *armed > at) {
            self.0 = Some((at, Box::pin(cx.background_executor().timer(wait))));
        }
    }

    fn poll(&mut self, cx: &mut std::task::Context<'_>) -> Poll<()> {
        let Some((_, timer)) = &mut self.0 else {
            return Poll::Ready(());
        };
        let fired = timer.as_mut().poll(cx);
        if fired.is_ready() {
            self.0 = None;
        }
        fired
    }
}

async fn run(view: WeakEntity<Smoke>, wake: Wake, cx: &mut AsyncApp) {
    let mut pace = Pace::default();
    let mut alarm = Alarm::default();
    loop {
        wake.lower();
        pace.passed(Instant::now());
        let Ok(due) = view.update(cx, |this, cx| {
            this.poll_all(cx);
            this.next_deadline(Instant::now())
        }) else {
            return;
        };
        let now = Instant::now();
        alarm.set(now, sleep(now, due), cx);
        let raised = poll_fn(|cx| {
            if wake.poll_raised(cx).is_ready() {
                Poll::Ready(true)
            } else {
                alarm.poll(cx).map(|()| false)
            }
        })
        .await;
        let wait = pace.wait(Instant::now());
        if raised && !wait.is_zero() {
            cx.background_executor().timer(wait).await;
        }
    }
}

/// How long the loop may sleep at `now` when the pollers next need it at `due`.
pub(crate) fn sleep(now: Instant, due: Option<Instant>) -> Duration {
    match due {
        None => FALLBACK,
        Some(due) if due <= now => OVERDUE,
        Some(due) => (due - now).min(FALLBACK),
    }
}

impl Smoke {
    /// One pass: every poller, in this order. Display sleep comes after the
    /// others, so it sees each host's latest status.
    fn poll_all(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.events.passes += 1;
        }
        self.poll_settings(cx);
        self.poll_find(cx);
        #[cfg(any(target_os = "ios", test))]
        self.poll_host_entry(cx);
        self.poll_terminal(cx);
        self.poll_forwards(cx);
        self.collect_notifications(cx);
        self.sync_keep_awake(cx);
    }

    /// When a poller next has something to do that nothing raises.
    pub(crate) fn next_deadline(&self, now: Instant) -> Option<Instant> {
        [
            self.settings_deadline(),
            self.find_deadline(),
            self.host_entry_deadline(now),
            self.terminal_deadline(),
            self.forwards_deadline(now),
            self.notifications_deadline(now, chrono::Local::now()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Counts seconds while the P0 screen shows them. The Simulator always
    /// counts, for its QA samples.
    pub(crate) fn start_ticks(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.events.ticking, true) {
            spawn_ticks(cx);
        }
    }

    /// One second passed. False ends the count.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        self.ticks += 1;
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        crate::animation_qa::sample(&self.observation);
        // Simulator QA: a stalled main thread leaves a gap.
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        crate::qa_ax::input::heartbeat(&self.observation, self.ticks);
        // Simulator QA (#277): split the keyboard on request.
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        crate::split_keyboard_qa::tick(&self.observation, self.shell.fit.keyboard_placement);
        if self.smoke_mode {
            cx.notify();
        }
        self.events.ticking = self.smoke_mode || cfg!(all(target_os = "ios", target_abi = "sim"));
        self.events.ticking
    }

    /// Runs the event loop of the app in a test, instead of the test clock's
    /// poll. Other threads then wake a GPUI task, so the test must have
    /// called `allow_parking`.
    #[cfg(test)]
    pub(crate) fn drive_events(&mut self, cx: &mut Context<Self>) {
        self.events = EventLoop::by_events(cx);
    }
}

fn spawn_ticks(cx: &mut Context<Smoke>) {
    cx.spawn(async |view, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if !view.update(cx, Smoke::tick).unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

/// Simulator QA only: what UIKit or XCTest change without telling the app is
/// looked at every 33 ms while the QA layer is on. The pass it raises takes
/// the input receipts and the input mode indicator (`poll_terminal`).
#[cfg(all(target_os = "ios", target_abi = "sim"))]
fn spawn_qa_samples(wake: Wake, cx: &mut Context<Smoke>) {
    cx.spawn(async move |view, cx| {
        loop {
            cx.background_executor().timer(OVERDUE).await;
            let sampled = view.update(cx, |this, cx| {
                crate::animation_qa::sample_transitions(
                    &this.observation,
                    this.actions.palette.is_open(),
                );
                if this.p12_qa.deadline.is_some() {
                    cx.notify();
                }
            });
            if sampled.is_err() {
                break;
            }
            wake.raise();
        }
    })
    .detach();
}

#[cfg(test)]
#[path = "event_loop_tests.rs"]
pub(crate) mod tests;

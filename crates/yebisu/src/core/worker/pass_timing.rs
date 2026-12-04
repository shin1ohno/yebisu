//! SH1-499 P1-0: where a history gate's worker passes spend their time, kept
//! per worker thread so a test can print it as a receipt. Only passes that
//! called `GateDriver::poll` count; a pass runs from one loop start to the
//! next, and the time outside the gate is everything else the pass did.
use std::cell::Cell;
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Totals {
    passes: u32,
    pass: Duration,
    gate: Duration,
}

impl Totals {
    const NEW: Self = Self {
        passes: 0,
        pass: Duration::ZERO,
        gate: Duration::ZERO,
    };
}

impl fmt::Display for Totals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let other = self.pass.saturating_sub(self.gate);
        let per = |total: Duration| total.checked_div(self.passes).unwrap_or_default();
        write!(
            f,
            "{} passes in {:.1?} (gate.poll {:.1?}, rest {:.1?}; per pass {:.2?} = gate.poll {:.2?} + rest {:.2?})",
            self.passes,
            self.pass,
            self.gate,
            other,
            per(self.pass),
            per(self.gate),
            per(other)
        )
    }
}

/// The counted passes, split by whether a census was running at the poll.
#[derive(Clone, Copy)]
pub(in crate::core) struct PassTiming {
    census: Totals,
    other: Totals,
}

impl fmt::Display for PassTiming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "worker passes: census {}; outside a census {}",
            self.census, self.other
        )
    }
}

#[derive(Clone, Copy)]
struct State {
    timing: PassTiming,
    started: Option<Instant>,
    gate: Option<(bool, Duration)>,
}

impl State {
    const NEW: Self = Self {
        timing: PassTiming {
            census: Totals::NEW,
            other: Totals::NEW,
        },
        started: None,
        gate: None,
    };
}

thread_local! {
    static STATE: Cell<State> = const { Cell::new(State::NEW) };
}

/// Closes the previous pass, counted if it polled the gate, and opens the next.
pub(in crate::core) fn pass_begins() {
    let now = Instant::now();
    STATE.with(|cell| {
        let mut state = cell.get();
        if let (Some(started), Some((census, gate))) = (state.started, state.gate) {
            let totals = if census {
                &mut state.timing.census
            } else {
                &mut state.timing.other
            };
            totals.passes = totals.passes.saturating_add(1);
            totals.pass += now.saturating_duration_since(started);
            totals.gate += gate;
        }
        state.started = Some(now);
        state.gate = None;
        cell.set(state);
    });
}

/// Starts timing one `GateDriver::poll`; `census` is whether a census runs.
pub(in crate::core) fn gate_begins(census: bool) -> (bool, Instant) {
    (census, Instant::now())
}

/// Ends the timing `gate_begins` started; the pass is counted when it closes.
pub(in crate::core) fn gate_ends((census, started): (bool, Instant)) {
    let spent = started.elapsed();
    STATE.with(|cell| {
        let mut state = cell.get();
        state.gate = Some((census, spent));
        cell.set(state);
    });
}

/// This thread's totals so far; the count starts again from zero.
pub(in crate::core) fn take() -> PassTiming {
    STATE.with(|cell| cell.replace(State::NEW).timing)
}

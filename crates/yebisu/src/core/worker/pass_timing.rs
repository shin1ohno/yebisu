//! SH1-499 P1-0: where a history gate's worker passes spend their time, kept
//! per worker thread so a test can print it as a receipt. Only passes that
//! called `GateDriver::poll` count; a pass runs from one loop start to the
//! next, and the time outside the gate is everything else the pass did.
//! Inside the gate, `Lap` splits the census pane's read and drain, the other
//! panes' reads, and the quiet sleep; the rest is the checks after the reads.
//! It also counts census page reads, so a test can bound the pages one
//! `GateDriver::poll` takes.
use std::cell::Cell;
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Totals {
    passes: u32,
    pass: Duration,
    gate: Duration,
    /// Census pane read and drain, other panes' reads, quiet sleep.
    laps: [Duration; 3],
}

impl Totals {
    const NEW: Self = Self {
        passes: 0,
        pass: Duration::ZERO,
        gate: Duration::ZERO,
        laps: [Duration::ZERO; 3],
    };

    fn add(&mut self, pass: Duration, gate: Duration, laps: [Duration; 3]) {
        self.passes = self.passes.saturating_add(1);
        self.pass += pass;
        self.gate += gate;
        for (total, lap) in self.laps.iter_mut().zip(laps) {
            *total += lap;
        }
    }
}

impl fmt::Display for Totals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let other = self.pass.saturating_sub(self.gate);
        let [census, panes, sleep] = self.laps;
        let checks = self.gate.saturating_sub(census + panes + sleep);
        let per = |total: Duration| total.checked_div(self.passes).unwrap_or_default();
        write!(
            f,
            "{} passes in {:.1?} (gate.poll {:.1?}, rest {:.1?}; per pass {:.2?} = gate.poll {:.2?} + rest {:.2?}; gate.poll = census pane {:.1?} + other panes {:.1?} + sleep {:.1?} + checks {:.1?})",
            self.passes,
            self.pass,
            self.gate,
            other,
            per(self.pass),
            per(self.gate),
            per(other),
            census,
            panes,
            sleep,
            checks
        )
    }
}

/// The counted passes, split by whether a census was running at the poll,
/// and the census passes again for each run of one pane's census.
#[derive(Clone, Copy)]
pub(in crate::core) struct PassTiming {
    census: Totals,
    other: Totals,
    segments: [Option<(usize, Totals)>; 8],
}

impl fmt::Display for PassTiming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "worker passes: census {}; outside a census {}",
            self.census, self.other
        )?;
        for (number, (pane, totals)) in self.segments.iter().flatten().enumerate() {
            write!(f, "\n  census {number} (pane {pane}): {totals}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct State {
    timing: PassTiming,
    started: Option<Instant>,
    gate: Option<(Option<usize>, Duration)>,
    laps: [Duration; 3],
    /// The census pane of the last counted pass and its segment slot.
    segment: Option<(usize, usize)>,
    next_segment: usize,
}

impl State {
    const NEW: Self = Self {
        timing: PassTiming {
            census: Totals::NEW,
            other: Totals::NEW,
            segments: [None; 8],
        },
        started: None,
        gate: None,
        laps: [Duration::ZERO; 3],
        segment: None,
        next_segment: 0,
    };

    fn close_pass(&mut self, now: Instant) {
        let (Some(started), Some((census, gate))) = (self.started, self.gate) else {
            return;
        };
        let pass = now.saturating_duration_since(started);
        let Some(pane) = census else {
            self.timing.other.add(pass, gate, self.laps);
            self.segment = None;
            return;
        };
        self.timing.census.add(pass, gate, self.laps);
        let slot = match self.segment {
            Some((current, slot)) if current == pane => slot,
            _ => {
                let slot = self.next_segment;
                self.next_segment = slot.saturating_add(1);
                self.segment = Some((pane, slot));
                if let Some(entry) = self.timing.segments.get_mut(slot) {
                    *entry = Some((pane, Totals::NEW));
                }
                slot
            }
        };
        if let Some(Some((_, totals))) = self.timing.segments.get_mut(slot) {
            totals.add(pass, gate, self.laps);
        }
    }
}

thread_local! {
    static STATE: Cell<State> = const { Cell::new(State::NEW) };
    static CENSUS_READS: Cell<u64> = const { Cell::new(0) };
}

/// Counts one census page read: one `Active::drain_census` call.
pub(in crate::core) fn census_read() {
    CENSUS_READS.with(|reads| reads.set(reads.get().saturating_add(1)));
}

/// Census page reads on this thread so far; a test subtracts two readings to
/// count the pages one `GateDriver::poll` read.
pub(in crate::core) fn census_reads() -> u64 {
    CENSUS_READS.with(Cell::get)
}

fn update(change: impl FnOnce(&mut State)) {
    STATE.with(|cell| {
        let mut state = cell.get();
        change(&mut state);
        cell.set(state);
    });
}

/// Closes the previous pass, counted if it polled the gate, and opens the next.
pub(in crate::core) fn pass_begins() {
    let now = Instant::now();
    update(|state| {
        state.close_pass(now);
        state.started = Some(now);
        state.gate = None;
        state.laps = [Duration::ZERO; 3];
    });
}

/// Starts timing one `GateDriver::poll`; `census` is the pane being scanned.
pub(in crate::core) fn gate_begins(census: Option<usize>) -> (Option<usize>, Instant) {
    (census, Instant::now())
}

/// Ends the timing `gate_begins` started; the pass is counted when it closes.
pub(in crate::core) fn gate_ends((census, started): (Option<usize>, Instant)) {
    let spent = started.elapsed();
    update(|state| state.gate = Some((census, spent)));
}

/// Splits one `GateDriver::poll` into its reads and its sleep.
pub(in crate::core) struct Lap(Instant);

impl Lap {
    pub(in crate::core) fn start() -> Self {
        Self(Instant::now())
    }

    fn add(&mut self, slot: usize) {
        let now = Instant::now();
        let spent = now.saturating_duration_since(self.0);
        self.0 = now;
        update(|state| {
            if let Some(total) = state.laps.get_mut(slot) {
                *total += spent;
            }
        });
    }

    /// The census pane's read and drain since the last lap.
    pub(in crate::core) fn census(&mut self) {
        self.add(0);
    }

    /// Another pane's read and apply since the last lap.
    pub(in crate::core) fn other(&mut self) {
        self.add(1);
    }

    /// The quiet sleep since the last lap.
    pub(in crate::core) fn sleep(&mut self) {
        self.add(2);
    }
}

/// This thread's totals so far; the count starts again from zero.
pub(in crate::core) fn take() -> PassTiming {
    STATE.with(|cell| cell.replace(State::NEW).timing)
}

//! Runs a session behind a network: moves the client's clock, never the
//! server's. The program saw each key at its recorded time, so the output
//! that follows is right for every network.

use crate::{
    net::{App, Link, Profile, Random},
    predictor::Predictor,
    score::Scorer,
    session::Session,
};
use std::time::Duration;
use yebisu_predict::Hint;

/// Client times start here, so that a key sent before the recording's first
/// moment has a time.
pub const ORIGIN: u64 = 20_000_000;
/// The engine gets this long after the last event to finish.
const AFTERWARDS: u64 = 15_000_000;
/// More timer calls than this between two events is an engine that spins.
const MAX_TICKS: u32 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// This key is sent.
    Key(usize),
    /// This screen reaches the engine and the view.
    Frame(usize),
    /// The server's report of this foreground program.
    Program(usize),
    /// The server had received this many of the engine's keys.
    Received(u64),
}

/// When everything happens on the client.
#[derive(Debug)]
pub struct Schedule {
    /// When the human pressed each key.
    pub press: Vec<u64>,
    /// When it was sent and the engine was told.
    pub sent: Vec<u64>,
    /// In time order.
    pub steps: Vec<(u64, Step)>,
    /// Whether the engine is told what only Herdr 2 knows: the program in
    /// front, bracketed paste and the alternate screen.
    pub hints: bool,
}

impl Schedule {
    pub fn new(session: &Session, profile: &Profile, app: &App, receipts: bool) -> Self {
        let name = &session.header.name;
        let mut jitter = Random::stream(profile.seed, &format!("press/{name}"));
        let mut waits = Random::stream(profile.seed, &format!("app/{name}"));
        let (mut press, mut sent): (Vec<u64>, Vec<u64>) = (Vec::new(), Vec::new());
        let (mut last_press, mut last_sent) = (0, 0);
        for key in &session.keys {
            // A key cannot leave before the one typed before it. Its delay is
            // cut short instead, because the program had it at `key.t`.
            let mut at = (ORIGIN + key.t.min(key.note.press)).saturating_sub(profile.one_way());
            if session.header.uplink.is_none() && profile.jitter > 0 {
                at = at.saturating_sub(jitter.between(0, 2 * profile.jitter));
            }
            last_sent = at.max(last_sent);
            sent.push(last_sent);
            last_press = last_sent
                .saturating_sub(app.key.sample(&mut waits))
                .max(last_press);
            press.push(last_press);
        }

        let mut link = Link::down(profile, name);
        let mut downs = Downs {
            steps: Vec::new(),
            last: 0,
        };
        let (mut frames, mut programs) = (
            session.timeline.states.iter().enumerate().peekable(),
            session.programs.iter().enumerate().peekable(),
        );
        let (mut told, mut answered) = (0_u64, 0_u64);
        // Nothing is typed at the end: what is left of the output follows.
        let keys = session.keys.iter().zip(&sent).map(Some).chain([None]);
        for key in keys {
            let until = key.map_or(u64::MAX, |(key, _)| key.t);
            loop {
                let frame = frames.peek().map(|(_, state)| state.t);
                let program = programs.peek().map(|(_, (t, _))| *t);
                let next = frame.unwrap_or(u64::MAX).min(program.unwrap_or(u64::MAX));
                if next > until || next == u64::MAX {
                    break;
                }
                let arrival = link.deliver(ORIGIN + next);
                if frame == Some(next) {
                    if let Some((state, _)) = frames.next() {
                        let shown = arrival + app.frame.sample(&mut waits);
                        downs.push(shown, Step::Frame(state));
                    }
                } else if let Some((program, _)) = programs.next() {
                    downs.push(arrival, Step::Program(program));
                }
            }
            let Some((key, &sent)) = key.filter(|(key, _)| key.key.is_some()) else {
                continue;
            };
            told += 1;
            // At most one question is under way, asked right after a key.
            if receipts && sent >= answered {
                answered = link.deliver(ORIGIN + key.t);
                downs.push(answered, Step::Received(told));
            }
        }
        Self {
            steps: merge(&sent, downs.steps),
            press,
            sent,
            hints: true,
        }
    }
}

struct Downs {
    steps: Vec<(u64, Step)>,
    last: u64,
}

impl Downs {
    fn push(&mut self, at: u64, step: Step) {
        self.last = self.last.max(at);
        // Output that arrives together is read together and drawn once.
        if matches!(step, Step::Frame(_)) {
            let same = self
                .steps
                .iter()
                .rposition(|(at, step)| *at < self.last || matches!(step, Step::Frame(_)))
                .filter(|&index| {
                    self.steps[index].0 == self.last
                        && matches!(self.steps[index].1, Step::Frame(_))
                });
            if let Some(index) = same {
                self.steps.remove(index);
            }
        }
        self.steps.push((self.last, step));
    }
}

/// Keys and what comes down, by time; what arrives comes first.
fn merge(sent: &[u64], downs: Vec<(u64, Step)>) -> Vec<(u64, Step)> {
    let mut steps = Vec::with_capacity(sent.len() + downs.len());
    let mut downs = downs.into_iter().peekable();
    for (index, &at) in sent.iter().enumerate() {
        while let Some(down) = downs.next_if(|(time, _)| *time <= at) {
            steps.push(down);
        }
        steps.push((at, Step::Key(index)));
    }
    steps.extend(downs);
    steps
}

/// How often the engine broke its contract.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    /// `deadline` did not move after `tick`.
    pub stuck: u32,
    /// `frame` refused a screen.
    pub refused: u32,
}

fn at(us: u64) -> Duration {
    Duration::from_micros(us)
}

pub fn run(
    session: &Session,
    schedule: &Schedule,
    predictor: &mut dyn Predictor,
    scorer: &mut Scorer<'_>,
) -> Faults {
    let mut faults = Faults::default();
    let mut program = None;
    let mut base = 0;
    let end = schedule.steps.last().map_or(ORIGIN, |(time, _)| *time) + AFTERWARDS;
    let steps = schedule.steps.iter().map(Some).chain([None]);
    let mut now = ORIGIN;
    let trace = std::env::var_os("YEBISU_LAB_TRACE").is_some();
    for step in steps {
        let until = step.map_or(end, |(time, _)| *time);
        let mut ticks = 0;
        while let Some(due) = predictor.deadline() {
            // One that has already passed is due now.
            let time = u64::try_from(due.as_nanos().div_ceil(1000)).unwrap_or(u64::MAX);
            let time = time.max(now);
            if time >= until {
                break;
            }
            now = time;
            scorer.advance(time);
            predictor.tick(at(time));
            scorer.shown(time, base, predictor.overlay(), false);
            ticks += 1;
            if predictor.deadline() == Some(due) || ticks > MAX_TICKS {
                faults.stuck += 1;
                break;
            }
        }
        scorer.advance(until);
        let Some(&(time, step)) = step else {
            break;
        };
        now = time;
        let hint = |state: usize, program| {
            if !schedule.hints {
                return Hint::default();
            }
            let modes = session.timeline.state(state).modes;
            Hint {
                program,
                bracketed_paste: Some(modes.bracketed_paste),
                alternate_screen: Some(modes.alternate_screen),
            }
        };
        match step {
            Step::Key(index) => {
                scorer.press(index, predictor.counters());
                let key = session.keys.get(index).and_then(|key| key.key.as_ref());
                predictor.key(at(time), index, key);
                scorer.told(index, predictor.counters());
                scorer.shown(time, base, predictor.overlay(), false);
            }
            Step::Frame(state) => {
                base = state;
                let hint = hint(state, program);
                if predictor
                    .frame(at(time), state, &session.timeline, hint)
                    .is_err()
                {
                    faults.refused += 1;
                }
                scorer.shown(time, base, predictor.overlay(), true);
            }
            Step::Program(index) => {
                program = session.programs.get(index).map(|(_, name)| name.as_str());
                predictor.hint(at(time), hint(base, program));
                scorer.shown(time, base, predictor.overlay(), false);
            }
            Step::Received(keys) => {
                predictor.received(at(time), keys);
                scorer.shown(time, base, predictor.overlay(), false);
            }
        }
        if trace {
            let ms = (time as f64 - ORIGIN as f64) / 1000.0;
            eprintln!("{ms:.1} {step:?} {}", predictor.trace());
        }
    }
    faults
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;

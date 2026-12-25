//! Runs of the lab, recorded as a device records. The lab knows what was
//! typed where, so it can say whether a trace tells the truth.
use serde_json::Value;
use yebisu_input::trace::{Record, Tape};

use crate::{
    app::{App, Surface, Term},
    explore::{Group, Scope},
    fresh::Fresh,
    ghost::Fault,
    sim::{Event, Sim},
    step::{Key, Reset, Source, Step},
    uikit::Timing,
    web,
};

/// The input code with a recorder in it.
pub type Taped = Fresh<Tape<Term>>;

pub struct Run {
    pub sim: Sim<Taped>,
    pub steps: Vec<Step>,
    /// The first fault the lab saw, and the entries of the trace by then.
    pub fault: Option<(Fault, usize)>,
}

impl Run {
    pub fn new(app: App, timing: Timing) -> Self {
        Self {
            sim: Sim::new(app, timing),
            steps: Vec::new(),
            fault: None,
        }
    }
    pub fn record(&self) -> Record {
        self.sim.input.trace().record()
    }
    pub fn apply(&mut self, step: Step) {
        self.steps.push(step);
        for event in self.sim.apply(step) {
            if let Event::Fault(fault) = event
                && self.fault.is_none()
            {
                self.fault = Some((fault, self.record().entries.len()));
            }
        }
    }

    /// What UIKit and the app do by themselves, until nothing is left.
    pub fn settle(&mut self) {
        for _ in 0..32 {
            let uikit = &self.sim.uikit;
            let step = if !uikit.queue.is_empty() {
                uikit.next_turn()
            } else if uikit.tell || self.sim.untold() {
                Step::Told(Reset::Forgets)
            } else if !uikit.responder && uikit.wanted {
                Step::Acquire
            } else {
                return;
            };
            self.apply(step);
        }
    }
}

/// Plays the order that showed a fault of the past, by its name in
/// past-faults.json: `F15`, or `F15.2` for the second of its `more`. Then a
/// person types on: a letter, and one without an input source.
pub fn past(name: &str) -> Option<Run> {
    let records: Value = serde_json::from_str(include_str!("../../past-faults.json")).ok()?;
    let (id, part) = name.split_once('.').unwrap_or((name, "0"));
    let record = records.as_array()?.iter().find(|one| one["id"] == id)?;
    let record = match part.parse().ok()? {
        0_usize => record,
        part => &record["more"][part - 1],
    };
    let flag = |word: &str| record[word].as_bool().unwrap_or(false);
    let timing = match (flag("burst"), flag("mac")) {
        (true, _) => Timing::Announced,
        (_, true) => Timing::Queued,
        _ => Timing::Pad,
    };
    let app = App {
        hardware: !flag("soft"),
        tight: flag("tight"),
        ..App::default()
    };
    let mut run = Run::new(app, timing);
    for word in record["scenario"].as_array()?.iter().map(Value::as_str) {
        let word = word?;
        let (step, char) = word.split_once('=').unwrap_or((word, ""));
        let step = web::step(step)?;
        // A fault can make the next step of its order impossible.
        if run.sim.steps().contains(&step) {
            run.sim.next = char.chars().next();
            run.apply(step);
            run.sim.next = None;
        }
        if !flag("exact") {
            run.settle();
        }
    }
    run.settle();
    let letter = if run.sim.app.hardware {
        Step::Press(Key::Letter)
    } else {
        Step::SoftLetter
    };
    let up = Step::Lift(Key::Letter);
    for step in [up, letter, up, Step::Accept, Step::SwitchSource, letter, up] {
        let plain = run.sim.uikit.source == Source::Plain;
        let switches = step == Step::SwitchSource && plain;
        if !switches && run.sim.steps().contains(&step) {
            run.apply(step);
            run.settle();
        }
    }
    if run.fault.is_none() {
        // Something can still be missing that never comes.
        let after = run.sim.probe().first().copied();
        run.fault = after.map(|fault| (fault, run.record().entries.len()));
    }
    Some(run)
}

/// Numbers that look random, the same for the same seed.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }
    /// Less than `sides`, which is not 0.
    pub fn roll(&mut self, sides: usize) -> usize {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % sides as u64) as usize
    }
    pub fn pick<T: Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.roll(from.len())])
    }
}

/// A random run of `length` steps with some groups of events. It ends early
/// at a fault.
pub fn random(seed: u64, timing: Timing, length: usize) -> Run {
    let mut dice = Dice::new(seed);
    let soft = !timing.is_mac() && dice.roll(4) == 0;
    let mut groups: Vec<Group> = (0..3).filter_map(|_| dice.pick(&Group::ALL)).collect();
    if soft {
        groups.push(Group::Soft);
    }
    let surfaces = [
        dice.pick(&Surface::ALL).unwrap_or(Surface::Find),
        Surface::Settings,
    ];
    let scope = Scope {
        name: String::new(),
        app: App {
            hardware: !soft,
            tight: soft && dice.roll(3) == 0,
            ..App::default()
        },
        timing,
        groups,
        surfaces: surfaces.to_vec(),
        past_faults: false,
        limit: 0,
    };
    let mut run = Run {
        sim: scope.start(),
        steps: Vec::new(),
        fault: None,
    };
    while run.steps.len() < length && run.fault.is_none() {
        let mut steps = run.sim.steps();
        steps.retain(|step| scope.allows(*step));
        // Typing is what it is about; the world changes less often.
        let typed: Vec<Step> = steps
            .iter()
            .copied()
            .filter(|step| step.is_uikits() || matches!(step, Step::Press(_) | Step::SoftLetter))
            .collect();
        let from = if dice.roll(3) > 0 && !typed.is_empty() {
            &typed
        } else {
            &steps
        };
        let Some(step) = dice.pick(from) else { break };
        run.apply(step);
    }
    run
}

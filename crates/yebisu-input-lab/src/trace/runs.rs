//! Runs of the lab, recorded as a device records. The lab knows what was
//! typed where, so it can say whether a trace tells the truth.
use serde_json::Value;
use yebisu_input::trace::{Record, Tape};

use crate::{
    app::{App, Term},
    fresh::Fresh,
    roam::{self, Start},
    step::{Key, Reset, Source, Step},
    uikit::Timing,
    web,
};

/// The input code with a recorder in it.
pub type Taped = Fresh<Tape<Term>>;
pub type Run = roam::Run<Taped>;

/// What a device would export after `run`.
pub fn record(run: &Run) -> Record {
    run.sim.input.trace().record()
}

/// What UIKit and the app do by themselves, until nothing is left.
fn settle(run: &mut Run) {
    for _ in 0..32 {
        let uikit = &run.sim.uikit;
        let step = if !uikit.queue.is_empty() {
            uikit.next_turn()
        } else if uikit.tell || run.sim.untold() {
            Step::Told(Reset::Forgets)
        } else if !uikit.responder && uikit.wanted {
            Step::Acquire
        } else {
            return;
        };
        run.apply(step);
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
    let mut run = Run::new(Start { timing, app });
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
            settle(&mut run);
        }
    }
    settle(&mut run);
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
            settle(&mut run);
        }
    }
    if run.fault.is_none() {
        // Something can still be missing that never comes.
        run.fault = run.sim.probe().first().copied();
    }
    Some(run)
}

/// A random run of the lab, recorded. What it lacks after its last step is no
/// fault here: a trace does not show it either.
pub fn random(seed: u64, timing: Timing, length: usize) -> Run {
    roam::random(seed, timing, length, false)
}

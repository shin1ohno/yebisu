//! Plays the order of a record in past-faults.json on the new core.
use serde_json::Value;
use yebisu_input::{Item, Mods, Phase};
use yebisu_input_lab::{
    app::{App, Name, Surface, Term},
    fresh::Fresh,
    machine::Machine,
    sim::{Event, Sim},
    step::{Reset, Step},
    uikit::{Timing, UiKit},
    web,
};

const RECORDS: &str = include_str!("../../past-faults.json");

pub fn records() -> Vec<Value> {
    match serde_json::from_str(RECORDS) {
        Ok(Value::Array(records)) => records,
        other => panic!("past-faults.json is not a list: {other:?}"),
    }
}

pub fn words(record: &Value) -> Vec<String> {
    record["scenario"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|word| word.as_str().map(str::to_owned))
        .collect()
}

pub struct Run {
    /// What arrived in terminals, in order: `A:k`, `A:<escape>`.
    pub arrived: Vec<String>,
    /// Reasons given aloud for something that did not arrive.
    pub refused: Vec<&'static str>,
    /// The text view gave up first responder at some point.
    pub resigned: bool,
    pub sim: Sim<Fresh>,
}

impl Run {
    pub fn field(&self, surface: Surface, field: u8) -> String {
        self.sim.input.field(surface, field)
    }
}

fn terminal(term: Term) -> &'static str {
    match term.name {
        Name::A => "A",
        Name::B => "B",
        Name::Popup => "popup",
        Name::Other => "other",
    }
}

pub fn spell(item: &Item) -> String {
    match item {
        Item::Text(text) => text.clone(),
        Item::Paste(_) => "<paste>".into(),
        Item::Key(stroke, phase) => {
            let mut name = String::new();
            for (mods, word) in [
                (Mods::CONTROL, "ctrl-"),
                (Mods::ALT, "alt-"),
                (Mods::SHIFT, "shift-"),
            ] {
                if stroke.mods.has(mods) {
                    name.push_str(word);
                }
            }
            let phase = match phase {
                Phase::Press => "",
                Phase::Repeat => " again",
                Phase::Release => " up",
            };
            format!("<{name}{}{phase}>", stroke.key)
        }
    }
}

/// What UIKit does next without anybody doing anything.
fn own(sim: &Sim<Fresh>) -> Option<Step> {
    let untold = !sim.uikit.marked.is_empty() && sim.input.marked(&sim.app).is_empty();
    if !sim.uikit.queue.is_empty() {
        Some(sim.uikit.next_turn())
    } else if sim.uikit.tell || untold {
        Some(Step::Told(Reset::Forgets))
    } else {
        (!sim.uikit.responder && sim.uikit.wanted).then_some(Step::Acquire)
    }
}

/// Plays `record`. Every step has to be possible where it is played, no step
/// may show a fault, and typing has to work afterwards without a tap.
/// Unless the record is `exact`, UIKit answers by itself after each step.
pub fn play(name: &str, record: &Value) -> Run {
    let flag = |word: &str| record[word].as_bool().unwrap_or(false);
    let app = App {
        hardware: !flag("soft"),
        tight: flag("tight"),
        ..App::default()
    };
    let timing = if flag("stall") {
        Timing::Stalled
    } else if flag("mac") {
        Timing::Queued
    } else {
        Timing::Pad
    };
    let mut run = Run {
        arrived: Vec::new(),
        refused: Vec::new(),
        resigned: false,
        sim: Sim::new(app, timing),
    };
    for word in words(record) {
        let (step, char) = word
            .split_once('=')
            .map_or((word.as_str(), None), |(step, char)| {
                (step, char.chars().next())
            });
        let Some(step) = web::step(step) else {
            panic!("{name}: no step {word}");
        };
        run.sim.next = char;
        // They name a moment, and the core need not have asked for one.
        let by_itself =
            ["turn", "quiet", "remark"].contains(&word.as_str()) || word.starts_with("told");
        // The app's block comes before the next thing a person does.
        for _ in 0..6 {
            let steps = run.sim.steps();
            let next = [Step::Quiet, Step::Turn]
                .into_iter()
                .find(|own| steps.contains(own));
            if let Some(own) = next.filter(|_| !by_itself && !steps.contains(&step)) {
                let typed = run.sim.next.take();
                run.apply(name, &format!("before {word}, {own:?}"), own);
                run.sim.next = typed;
            }
        }
        if !run.sim.steps().contains(&step) && by_itself {
            run.sim.next = None;
            continue;
        }
        if !run.sim.steps().contains(&step) {
            // Mostly the keyboard is gone, or something typed never arrived.
            let UiKit { responder, .. } = run.sim.uikit;
            panic!(
                "{name}: {word} is not possible; first responder: {responder}, typing: {:?}",
                run.sim.probe()
            );
        }
        run.apply(name, &word, step);
        run.sim.next = None;
        let mut answers = 0;
        while let Some(step) = (!flag("exact")).then(|| own(&run.sim)).flatten() {
            run.apply(name, &format!("{word}, then {step:?}"), step);
            answers += 1;
            assert!(
                answers < 32,
                "{name}: {word}: UIKit and the app never come to rest"
            );
        }
    }
    assert_eq!(run.sim.probe(), [], "{name}: afterwards");
    run
}

impl Run {
    fn apply(&mut self, name: &str, word: &str, step: Step) {
        for event in self.sim.apply(step) {
            match event {
                Event::Arrived(term, item) => {
                    let what = format!("{}:{}", terminal(term), spell(&item));
                    self.arrived.push(what);
                }
                Event::Refused(why) => self.refused.push(why),
                Event::Fault(fault) => panic!("{name}: {word}: {}", fault.name()),
            }
        }
        self.resigned |= !self.sim.uikit.responder;
    }
}

/// Plays the order of `id`, or of its part `more[part - 1]`.
pub fn replay(id: &str, part: usize) -> Run {
    let records = records();
    let Some(record) = records.iter().find(|record| record["id"] == id) else {
        panic!("no record {id}");
    };
    let record = match part {
        0 => record,
        part => &record["more"][part - 1],
    };
    assert!(!words(record).is_empty(), "{id} part {part} has no order");
    play(&format!("{id} part {part}"), record)
}

/// Plays the order of `id` and requires exactly this at the terminals.
pub fn arrives(id: &str, part: usize, expected: &[&str]) -> Run {
    let run = replay(id, part);
    assert_eq!(run.arrived, expected, "{id} part {part}");
    run
}

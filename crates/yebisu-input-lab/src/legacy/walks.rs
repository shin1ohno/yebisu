//! Runs to compare `Legacy` with the real application on: random walks, and
//! a shortest run to each distinct outcome of a bounded search.
use std::collections::HashSet;

use serde_json::json;

use super::{Legacy, record::Recorded};
use crate::{
    app::{App, Surface},
    machine::Machine,
    sim::{Event, Sim},
    step::{Key, Reset, Step},
    uikit::Timing,
    web::step_name,
};

/// xorshift64: the same seed gives the same runs.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit.max(1) as u64).unwrap_or_default()
    }
}

/// How a run starts.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub report_all: bool,
    pub hardware: bool,
    /// The software keyboard leaves no room for the terminal.
    pub tight: bool,
    pub timing: Timing,
}

impl Start {
    fn app(self) -> App {
        App {
            report_all: self.report_all,
            hardware: self.hardware,
            tight: self.tight,
            ..App::default()
        }
    }
}

/// A hardware keyboard on an iPad, and a program that wants no releases.
pub const DEFAULT: Start = Start {
    report_all: false,
    hardware: true,
    tight: false,
    timing: Timing::Pad,
};

/// The calls of one run as a line of JSON.
pub fn line(name: &str, start: Start, steps: &[Step]) -> String {
    let mut sim = Sim::<Recorded>::new(start.app(), start.timing);
    let mut ends = vec![sim.input.log().len()];
    for step in steps {
        sim.apply(*step);
        ends.push(sim.input.log().len());
    }
    let calls: Vec<serde_json::Value> = sim
        .input
        .log()
        .iter()
        .filter_map(|call| serde_json::from_str(call).ok())
        .collect();
    json!({
        "name": name,
        "report_all": start.report_all,
        "hardware": start.hardware,
        "tight": start.tight,
        "timing": format!("{:?}", start.timing),
        "steps": steps.iter().map(|step| step_name(*step)).collect::<Vec<_>>(),
        "ends": ends,
        "calls": calls,
    })
    .to_string()
}

/// What a step is about. A walk picks this first: there are many ways to
/// open a surface and few to end a composition.
fn topic(step: Step) -> usize {
    match step {
        Step::Press(Key::Letter | Key::Second | Key::Accent) | Step::SoftLetter | Step::Dictate => {
            0
        }
        Step::Press(_) | Step::Repeat | Step::SoftReturn | Step::SoftDelete => 1,
        Step::Lift(_) => 2,
        Step::Accept
        | Step::AcceptTwice
        | Step::AcceptPart
        | Step::Abandon
        | Step::Remark
        | Step::Told(_) => 3,
        Step::TapOpen(_) | Step::Menu | Step::MenuGone => 4,
        Step::TapClose | Step::TapField(_) | Step::TapTerminal => 5,
        Step::BandControl | Step::BandEscape => 6,
        Step::PasteReady | Step::PasteFailed => 7,
        _ => 8,
    }
}

/// Whether it opens something drawn within the terminal's frame.
fn needs_frame(step: Step) -> bool {
    let (Step::TapOpen(surface) | Step::Press(Key::Open(surface))) = step else {
        return false;
    };
    matches!(
        surface,
        Surface::Find | Surface::Palette | Surface::Search | Surface::Rename
    )
}

/// How often each topic comes up, letters first.
const WEIGHTS: [usize; 9] = [6, 4, 5, 4, 3, 3, 1, 3, 4];

fn pick(random: &mut Random, offered: &[Step]) -> Step {
    let weight = |topic: usize| {
        if offered.iter().any(|step| self::topic(*step) == topic) {
            WEIGHTS[topic]
        } else {
            0
        }
    };
    let total = (0..WEIGHTS.len()).map(weight).sum();
    let mut at = random.below(total);
    for topic in 0..WEIGHTS.len() {
        if at < weight(topic) {
            let steps: Vec<_> = offered
                .iter()
                .filter(|step| self::topic(**step) == topic)
                .collect();
            return *steps[random.below(steps.len())];
        }
        at -= weight(topic);
    }
    offered[0]
}

/// `count` random runs. What waits on the main queue or for first responder
/// runs at once half of the time, as it nearly always does on a device.
pub fn random(count: usize, seed: u64, longest: usize) -> Vec<String> {
    let mut random = Random(seed | 1);
    (0..count)
        .map(|index| {
            let hardware = random.below(3) != 0;
            let start = Start {
                report_all: random.below(4) == 0,
                hardware,
                tight: !hardware && random.below(4) == 0,
                timing: match random.below(6) {
                    0 => Timing::Queued,
                    1 => Timing::AtOnce,
                    _ => Timing::Pad,
                },
            };
            let mut sim = Sim::<Legacy>::new(start.app(), start.timing);
            let mut steps = Vec::new();
            let source = [Step::SwitchSource, Step::SwitchSource, Step::SwitchKorean];
            if let Some(step) = source.get(random.below(5)) {
                sim.apply(*step);
                steps.push(*step);
            }
            for _ in 0..4 + random.below(longest) {
                let mut offered = sim.steps();
                // What else a window without room for the terminal does not
                // draw is not in the port (README.md).
                offered.retain(|step| !start.tight || !needs_frame(*step));
                let prompt = [Step::Turn, Step::Quiet, Step::Acquire]
                    .into_iter()
                    .find(|step| offered.contains(step))
                    .filter(|_| random.below(2) == 0);
                let step = match prompt {
                    Some(step) => step,
                    None => pick(&mut random, &offered),
                };
                sim.apply(step);
                steps.push(step);
            }
            line(&format!("walk-{seed}-{index}"), start, &steps)
        })
        .collect()
}

/// The runs of `calm_faults` for every kind of typist.
pub fn calm_lines(limit: usize) -> Vec<String> {
    let typists = [(true, true), (true, false), (false, true)];
    let mut lines = Vec::new();
    for (hardware, one_by_one) in typists {
        let typist = Typist {
            hardware,
            one_by_one,
        };
        let start = Start {
            hardware,
            ..DEFAULT
        };
        for (what, steps) in calm_faults(limit, typist) {
            lines.push(line(&format!("calm: {what}"), start, &steps));
        }
    }
    lines
}

/// A shortest run to every combination of the last step's kind, its faults
/// and the state in words, among the first `limit` states.
pub fn outcomes(limit: usize) -> Vec<String> {
    let glass = Start {
        hardware: false,
        ..DEFAULT
    };
    [DEFAULT, glass]
        .into_iter()
        .flat_map(|start| outcomes_from(start, limit))
        .collect()
}

fn outcomes_from(start: Start, limit: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut known = HashSet::new();
    let mut lines = Vec::new();
    let mut layer = vec![(Sim::<Legacy>::new(start.app(), start.timing), Vec::new())];
    while !layer.is_empty() && seen.len() < limit {
        let mut next = Vec::new();
        for (sim, path) in layer {
            for step in sim.steps() {
                let mut sim: Sim<Legacy> = sim.clone();
                let faults: Vec<_> = sim
                    .apply(step)
                    .into_iter()
                    .filter(|event| matches!(event, Event::Fault(_)))
                    .collect();
                let words = Machine::describe(&sim.input, &sim.app);
                let mut path: Vec<Step> = path.clone();
                path.push(step);
                if known.insert(format!("{} {faults:?} {words:?}", step.kind())) {
                    lines.push(line(
                        &format!("outcome-{}-{}", start.hardware, lines.len()),
                        start,
                        &path,
                    ));
                }
                if faults.is_empty() && seen.insert(sim.clone()) {
                    next.push((sim, path));
                }
            }
        }
        layer = next;
    }
    lines
}

/// Runs what waits on the main queue and for first responder at once, as it
/// does on a device between two things a person does, and lets go of the
/// keys if the person types one after the other.
fn calm(sim: &mut Sim<Legacy>, lift: bool, path: &mut Vec<Step>, events: &mut Vec<Event>) {
    for _ in 0..8 {
        let offered = sim.steps();
        let next = offered.iter().copied().find(|step| match step {
            Step::Turn | Step::Quiet | Step::Acquire | Step::Told(Reset::Forgets) => true,
            Step::Lift(_) => lift,
            _ => false,
        });
        let Some(step) = next else {
            return;
        };
        events.extend(sim.apply(step));
        path.push(step);
    }
}

/// How a person types in a calm search.
#[derive(Clone, Copy, Debug)]
pub struct Typist {
    /// A hardware keyboard and nothing on the glass, or the other way round.
    pub hardware: bool,
    /// Every key is up before the next one goes down.
    pub one_by_one: bool,
}

impl Typist {
    fn does(self, step: Step) -> bool {
        match step {
            // Whether UIKit ever does the last two is not known.
            Step::Press(Key::Accent)
            | Step::HideKeyboard
            | Step::Resign
            | Step::Told(Reset::Commits)
            | Step::AcceptTwice => false,
            // A field for digits takes none of the lab's letters.
            Step::TapOpen(Surface::Forward) => false,
            Step::Press(_) | Step::Repeat | Step::Lift(_) => self.hardware,
            Step::SoftLetter | Step::SoftReturn | Step::SoftDelete | Step::Dictate => {
                !self.hardware
            }
            _ => true,
        }
    }
}

/// A shortest run to each fault in each state of the input code, at the pace
/// of a person: nothing waits on the main queue when the next step comes.
pub fn calm_faults(limit: usize, typist: Typist) -> Vec<(String, Vec<Step>)> {
    let start = Start {
        hardware: typist.hardware,
        ..DEFAULT
    };
    let mut seen = HashSet::new();
    let mut known = HashSet::new();
    let mut found = Vec::new();
    let first = Sim::<Legacy>::new(start.app(), start.timing);
    let mut layer = vec![(first, Vec::new())];
    while !layer.is_empty() && seen.len() < limit {
        let mut next = Vec::new();
        for (sim, path) in layer {
            for step in sim.steps() {
                if !typist.does(step) {
                    continue;
                }
                let mut sim: Sim<Legacy> = sim.clone();
                let mut path: Vec<Step> = path.clone();
                let before = words(&sim);
                let mut events = sim.apply(step);
                path.push(step);
                calm(&mut sim, typist.one_by_one, &mut path, &mut events);
                let faults: Vec<_> = events
                    .into_iter()
                    .filter_map(|event| match event {
                        Event::Fault(fault) => Some(fault.name()),
                        _ => None,
                    })
                    .collect();
                if faults.is_empty() {
                    if seen.insert(sim.clone()) {
                        next.push((sim, path));
                    }
                    continue;
                }
                let what = format!("{} by {} in [{before}]", faults.join("+"), step.kind());
                if known.insert(what.clone()) {
                    found.push((what, path));
                }
            }
        }
        layer = next;
    }
    found
}

fn words(sim: &Sim<Legacy>) -> String {
    let words = Machine::describe(&sim.input, &sim.app);
    words
        .iter()
        .filter(|(name, value)| *name != "status line" && value != "no" && value != "open")
        .map(|(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

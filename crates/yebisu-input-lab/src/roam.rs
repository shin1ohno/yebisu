//! Long random runs with every group of events at once, against the record of
//! what was typed. The search (`explore`) tries every order of a few groups;
//! this one tries some orders of all of them. A run that shows a fault is
//! made as short as it goes.
use std::collections::BTreeMap;

use crate::{
    app::{App, Name, Surface},
    explore::Group,
    ghost::Fault,
    machine::Machine,
    sim::{Event, Sim},
    step::{Key, Source, Step},
    uikit::Timing,
};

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

/// What a run begins with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub timing: Timing,
    pub app: App,
}

impl Start {
    fn random(dice: &mut Dice, timing: Timing) -> Self {
        // Typing on glass, with or without room for the terminal beside it.
        let hardware = timing.is_mac() || dice.roll(4) > 0;
        let report_all = dice.roll(4) == 0;
        Self {
            timing,
            app: App {
                hardware,
                tight: !hardware && dice.roll(3) == 0,
                report_all,
                reported: report_all,
                option_is_alt: dice.roll(4) == 0,
                ..App::default()
            },
        }
    }

    /// The same with less that is special, for a shorter report.
    fn simpler(&self) -> Vec<Self> {
        let with = |change: &dyn Fn(&mut Self)| {
            let mut start = self.clone();
            change(&mut start);
            start
        };
        let mut all = vec![
            with(&|start| start.app.report_all = false),
            with(&|start| start.app.reported = start.app.report_all),
            with(&|start| start.app.option_is_alt = false),
            with(&|start| start.app.tight = false),
            with(&|start| start.app.hardware = true),
        ];
        if matches!(self.timing, Timing::Fast | Timing::Stalled) {
            all.push(with(&|start| start.timing = Timing::Pad));
        }
        if self.timing == Timing::Announced {
            all.push(with(&|start| start.timing = Timing::Queued));
        }
        all.retain(|start| start != self);
        all
    }

    /// The options that differ from the usual ones, in words.
    pub fn describe(&self) -> String {
        let timing = match self.timing {
            Timing::AtOnce => "once",
            Timing::Pad => "ipad",
            Timing::Fast => "fast",
            Timing::Stalled => "stall",
            Timing::Queued => "mac",
            Timing::Announced => "burst",
        };
        let flags = [
            (!self.app.hardware, " soft"),
            (self.app.tight, " tight"),
            (self.app.report_all, " releases"),
            (self.app.option_is_alt, " option-is-alt"),
        ];
        let flags = flags.iter().filter(|(on, _)| *on).map(|(_, name)| *name);
        timing.to_owned() + &flags.collect::<String>()
    }
}

/// A run as far as it went.
pub struct Run<M> {
    pub start: Start,
    pub sim: Sim<M>,
    pub steps: Vec<Step>,
    pub fault: Option<Fault>,
}

impl<M: Machine> Run<M> {
    pub fn new(start: Start) -> Self {
        Self {
            sim: Sim::new(start.app.clone(), start.timing),
            start,
            steps: Vec::new(),
            fault: None,
        }
    }

    /// Does `step` and keeps the first fault.
    pub fn apply(&mut self, step: Step) {
        self.steps.push(step);
        for event in self.sim.apply(step) {
            if let Event::Fault(fault) = event {
                self.fault.get_or_insert(fault);
            }
        }
    }

    /// Whether everything on its way arrives and typing still works. What the
    /// run lacks after its last step shows only here.
    fn probe(&mut self) {
        if self.fault.is_none() {
            self.fault = self.sim.probe().first().copied();
        }
    }
}

/// The steps that can happen now, without one that the lab does not know the
/// outcome of (docs/input-core.md, L8): what an input source types for Option
/// and a letter.
fn steps<M: Machine>(sim: &Sim<M>) -> Vec<Step> {
    let mut steps = sim.steps();
    if !sim.app.option_is_alt && sim.uikit.source != Source::Plain {
        steps.retain(|step| *step != Step::Press(Key::Option));
    }
    steps
}

/// Between two looks at what is on its way.
const LOOK: usize = 10;

/// A random run of `length` steps. It ends early at a fault. Each run likes
/// some groups of events more than others, so that long stretches of one kind
/// come up as well as everything mixed. `probed`: look now and then whether
/// what is on its way arrives.
pub fn random<M: Machine>(seed: u64, timing: Timing, length: usize, probed: bool) -> Run<M> {
    let mut dice = Dice::new(seed);
    let mut run = Run::new(Start::random(&mut dice, timing));
    let weigh = |dice: &mut Dice| dice.pick(&[0, 1, 1, 3, 9]).unwrap_or(1);
    let weights: BTreeMap<Group, usize> = Group::ALL
        .into_iter()
        .map(|group| (group, weigh(&mut dice)))
        .collect();
    // How soon UIKit and the main queue get their turn.
    let turns = 1 + weigh(&mut dice);
    let letters = 1 + weigh(&mut dice);
    let surfaces = [
        Surface::Settings,
        Surface::ALL[dice.roll(Surface::ALL.len())],
    ];
    while run.steps.len() < length && run.fault.is_none() {
        let weight = |step: &Step| match step {
            Step::TapOpen(surface) if !surfaces.contains(surface) => 0,
            Step::Press(Key::Letter) => letters,
            step => match Group::of(*step) {
                Some(group) => weights[&group],
                None if step.is_uikits() => turns,
                None => 1,
            },
        };
        let steps = steps(&run.sim);
        let all: usize = steps.iter().map(weight).sum();
        if all == 0 {
            break;
        }
        let mut at = dice.roll(all);
        let step = steps.iter().find(|step| {
            let weight = weight(step);
            let found = at < weight;
            at = at.saturating_sub(weight);
            found
        });
        let Some(step) = step else { break };
        run.apply(*step);
        if probed && run.steps.len() % LOOK == 0 {
            run.probe();
        }
    }
    if probed {
        run.probe();
    }
    run
}

/// Plays `steps` as far as they are possible, and leaves the others out.
pub fn play<M: Machine>(start: &Start, steps: &[Step]) -> Run<M> {
    let mut run = Run::new(start.clone());
    for step in steps {
        if self::steps(&run.sim).contains(step) {
            run.apply(*step);
        }
        if run.fault.is_some() {
            return run;
        }
    }
    run.probe();
    run
}

/// Makes an order with a fault as short and as plain as it goes. The fault
/// stays of the same kind and shows with the same kind of event, or another
/// fault that is more common would take its place.
pub fn shrink<M: Machine>(run: &Run<M>) -> Run<M> {
    let mut best = play::<M>(&run.start, &run.steps);
    if best.fault.is_none() {
        // Only seen with more behind it.
        return best;
    }
    let shows = |start: &Start, steps: &[Step], best: &Run<M>| {
        let run = play::<M>(start, steps);
        let shorter = run.steps.len() < best.steps.len() || run.start != best.start;
        let other = run.steps.len() == best.steps.len() && run.steps != best.steps;
        let last = |run: &Run<M>| run.steps.last().map(|step| family(*step));
        let ends = last(&run) == last(best) || best.steps.starts_with(&run.steps);
        let same = run.fault == best.fault && ends;
        (same && (shorter || other)).then_some(run)
    };
    loop {
        let before = (best.start.clone(), best.steps.clone());
        for start in best.start.simpler() {
            if let Some(run) = shows(&start, &best.steps, &best) {
                best = run;
            }
        }
        // Leave parts out, the longest first.
        let mut size = best.steps.len().div_ceil(2);
        while size > 0 {
            let mut at = 0;
            while at < best.steps.len() {
                let end = (at + size).min(best.steps.len());
                let mut steps = best.steps.clone();
                steps.drain(at..end);
                match shows(&best.start, &steps, &best) {
                    Some(run) if run.steps.len() < best.steps.len() => best = run,
                    _ => at += size,
                }
            }
            size /= 2;
        }
        // The same with an event that needs less explaining in its place.
        for at in 0..best.steps.len() {
            for plain in plainer(best.steps.get(at).copied()) {
                let mut steps = best.steps.clone();
                steps[at] = *plain;
                if let Some(run) = shows(&best.start, &steps, &best) {
                    best = run;
                    break;
                }
            }
        }
        if (best.start.clone(), best.steps.clone()) == before {
            return best;
        }
    }
}

/// Events that can do the same, the plainest first.
const ALIKE: &[&[Step]] = &[
    // What is typed waits for a terminal.
    &[
        Step::Resize,
        Step::SwitchTab(Name::B),
        Step::Press(Key::Paste),
        Step::Drop,
    ],
    // The cursor is in another terminal.
    &[Step::RemoteFocus(Name::B), Step::Popup, Step::SwitchHost],
    &[
        Step::TapOpen(Surface::Find),
        Step::TapOpen(Surface::Settings),
        Step::TapOpen(Surface::Palette),
        Step::TapOpen(Surface::Search),
        Step::TapOpen(Surface::Rename),
        Step::TapOpen(Surface::Hosts),
        Step::TapOpen(Surface::Forward),
        Step::Press(Key::Open(Surface::Find)),
        Step::Press(Key::Open(Surface::Settings)),
        Step::Press(Key::Open(Surface::Palette)),
    ],
    &[Step::Resign, Step::HideKeyboard],
    &[Step::SoftLetter, Step::Dictate],
    &[
        Step::Press(Key::Letter),
        Step::Press(Key::Second),
        Step::Press(Key::Quote),
    ],
    // Keys that type nothing.
    &[
        Step::Press(Key::Return),
        Step::Press(Key::Arrow),
        Step::Press(Key::Tab),
        Step::Press(Key::Function),
        Step::Press(Key::Escape),
        Step::Press(Key::Control),
        Step::Press(Key::Interrupt),
        Step::BandEscape,
        Step::SoftReturn,
    ],
    &[Step::Press(Key::Delete), Step::SoftDelete],
    &[Step::SwitchSource, Step::SwitchKorean],
    &[Step::Accept, Step::AcceptTwice, Step::AcceptPart],
];

/// Which of `ALIKE` it is among, or its own kind.
fn family(step: Step) -> (Option<usize>, &'static str) {
    let at = ALIKE.iter().position(|alike| alike.contains(&step));
    (at, if at.is_some() { "" } else { step.kind() })
}

fn plainer(step: Option<Step>) -> &'static [Step] {
    let found = step.and_then(|step| {
        ALIKE.iter().find_map(|alike| {
            let at = alike.iter().position(|one| *one == step)?;
            Some(&alike[..at])
        })
    });
    found.unwrap_or_default()
}

/// Whether `long` is `short` with something in between or behind it, or with
/// events that are alike in place of its own.
pub fn contains(long: &[Step], short: &[Step]) -> bool {
    let mut rest = long.iter();
    let needed = |step: &&Step| !matches!(step, Step::Lift(_));
    short
        .iter()
        .filter(needed)
        .all(|step| rest.any(|one| family(*one) == family(*step)))
}

/// What two orders with the same cause mostly have in common: the fault and
/// what kinds of events it takes, whatever their number. Events that are
/// alike are one kind.
pub fn signature<M>(run: &Run<M>) -> String {
    let own = |step: &&Step| !matches!(step, Step::Lift(_) | Step::Turn | Step::Quiet);
    let kind = |step: &Step| match family(*step).0 {
        Some(at) => ALIKE[at][0].kind(),
        None => step.kind(),
    };
    let mut kinds: Vec<&str> = run.steps.iter().filter(own).map(kind).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let fault = run.fault.map_or("right", Fault::name);
    let timing = match run.start.timing {
        Timing::Queued => "mac",
        Timing::Announced => "burst",
        Timing::Stalled => "stall",
        _ => "ipad",
    };
    format!("{fault} {timing}: {}", kinds.join(" "))
}

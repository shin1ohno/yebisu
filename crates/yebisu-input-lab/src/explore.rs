//! Breadth-first search over every step in every state, until no new state
//! appears. The first path to a fault is therefore a shortest one.
use std::{collections::HashMap, sync::Mutex};

use crate::{
    app::{App, Surface},
    canon::{Seen, hash},
    ghost::Fault,
    machine::Machine,
    sim::{Event, Sim},
    step::{Key, Step, Tongue},
    uikit::Timing,
};

/// Groups of steps a search can leave out, so that it closes. Every pair of
/// groups is covered by some scope (`scopes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// The hardware keyboard's repeats and releases as steps of their own.
    Held,
    /// Return, Escape, Delete, arrows, Control chords.
    Keys,
    /// Tab and a function key.
    Others,
    /// The program asks for key releases from the start, and can change its
    /// mind.
    Releases,
    /// A dead key, and a quote that is none.
    Accent,
    /// Option is Alt, and Option-b.
    Option,
    /// Command is Control, and Command-e.
    Command,
    /// Fields that hold text when they open.
    Filled,
    /// A job that holds the fields of a form.
    Job,
    /// The app's prefix key.
    Prefix,
    /// Space, and in Pinyin the comma.
    Words,
    /// As `Compose`, in Pinyin and in Zhuyin.
    Pinyin,
    Zhuyin,
    /// An input source that composes.
    Compose,
    /// Korean, which UIKit does not mark.
    Korean,
    /// The software keyboard, dictation and hiding it.
    Soft,
    /// The key band.
    Band,
    /// First responder lost and gained.
    Responder,
    Paste,
    Menu,
    /// Switches the person asks for.
    Switch,
    /// The host moves the focus, opens popups, resizes.
    Host,
    /// Disconnect, redial, background, another host.
    Connection,
    /// The hardware keyboard goes away and comes back.
    Keyboard,
}

impl Group {
    pub const ALL: [Self; 24] = [
        Self::Held,
        Self::Keys,
        Self::Others,
        Self::Releases,
        Self::Accent,
        Self::Option,
        Self::Command,
        Self::Filled,
        Self::Job,
        Self::Prefix,
        Self::Words,
        Self::Compose,
        Self::Pinyin,
        Self::Zhuyin,
        Self::Korean,
        Self::Soft,
        Self::Band,
        Self::Responder,
        Self::Paste,
        Self::Menu,
        Self::Switch,
        Self::Host,
        Self::Connection,
        Self::Keyboard,
    ];
    /// The group a step belongs to; `None` is in every search.
    pub fn of(step: Step) -> Option<Self> {
        Some(match step {
            Step::Repeat | Step::Press(Key::Second) => Self::Held,
            Step::Press(
                Key::Return
                | Key::Escape
                | Key::Delete
                | Key::Arrow
                | Key::Interrupt
                | Key::Control,
            ) => Self::Keys,
            Step::Press(Key::Tab | Key::Function) => Self::Others,
            Step::ReportAll => Self::Releases,
            Step::Job | Step::JobDone => Self::Job,
            Step::Detach | Step::Attach => Self::Keyboard,
            Step::Press(Key::Accent | Key::Quote) => Self::Accent,
            Step::Press(Key::Option | Key::AltDead) => Self::Option,
            Step::Press(Key::Command) => Self::Command,
            Step::Press(Key::Prefix) => Self::Prefix,
            Step::Press(Key::Space | Key::Comma) => Self::Words,
            Step::SwitchSource
            | Step::Accept
            | Step::AcceptPart
            | Step::Remark
            | Step::Refresh
            | Step::Abandon => Self::Compose,
            Step::SwitchKorean => Self::Korean,
            Step::SoftLetter
            | Step::SoftReturn
            | Step::SoftDelete
            | Step::Dictate
            | Step::HideKeyboard => Self::Soft,
            Step::BandControl | Step::BandEscape => Self::Band,
            Step::Resign => Self::Responder,
            Step::Press(Key::Paste) => Self::Paste,
            Step::Menu | Step::MenuGone => Self::Menu,
            Step::SwitchTab(_) => Self::Switch,
            Step::RemoteFocus(_) | Step::Popup | Step::Resize => Self::Host,
            Step::Drop | Step::Background | Step::SwitchHost => Self::Connection,
            _ => return None,
        })
    }
}

/// The part of the world one search covers.
#[derive(Clone, Debug)]
pub struct Scope {
    pub name: String,
    pub app: App,
    pub timing: Timing,
    /// The groups of steps it takes.
    pub groups: Vec<Group>,
    /// The surfaces it opens.
    pub surfaces: Vec<Surface>,
    /// Go on after a fault, to find states that typing cannot leave.
    pub past_faults: bool,
    /// Stop after this many states; a search that hits it has not closed.
    pub limit: usize,
}

impl Scope {
    /// The state the search begins in.
    pub fn start<M: Machine>(&self) -> Sim<M> {
        let mut app = self.app.clone();
        app.report_all |= self.groups.contains(&Group::Releases);
        app.reported |= app.report_all;
        app.option_is_alt |= self.groups.contains(&Group::Option);
        app.filled |= self.groups.contains(&Group::Filled);
        app.command_is_control |= self.groups.contains(&Group::Command);
        if self.groups.contains(&Group::Pinyin) {
            app.tongue = Tongue::Pinyin;
        } else if self.groups.contains(&Group::Zhuyin) {
            app.tongue = Tongue::Zhuyin;
        }
        Sim::new(app, self.timing)
    }
    /// A letter can still be down as another key is pressed. Any other two keys
    /// at once are for the searches that hold keys or look at releases.
    pub(crate) fn has_a_finger<M: Machine>(&self, sim: &Sim<M>, step: Step) -> bool {
        let holds = [Group::Held, Group::Releases];
        !matches!(step, Step::Press(_))
            || holds.iter().any(|group| self.groups.contains(group))
            || sim.uikit.down.iter().all(|down| down.key.is_letter())
    }

    pub(crate) fn allows(&self, step: Step) -> bool {
        let opens = match step {
            Step::TapOpen(surface) | Step::Press(Key::Open(surface)) => {
                self.surfaces.contains(&surface)
            }
            _ => true,
        };
        let takes = |group| {
            let composes = [Group::Pinyin, Group::Zhuyin];
            self.groups.contains(&group)
                || group == Group::Compose && composes.iter().any(|one| self.groups.contains(one))
        };
        opens && Group::of(step).is_none_or(takes)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Found {
    pub states: usize,
    pub steps: usize,
    pub closed: bool,
    pub depth: usize,
    /// How often each kind of event was taken.
    pub kinds: HashMap<&'static str, usize>,
    /// A shortest path to each fault.
    pub faults: HashMap<Fault, Vec<Step>>,
    /// States in which the fault was seen.
    pub counts: HashMap<Fault, usize>,
    /// An order to one of the last states, if the search did not end.
    pub deepest: Vec<Step>,
    /// New states per depth.
    pub layers: Vec<usize>,
}

struct Node<M> {
    sim: Sim<M>,
    index: usize,
}

/// One worker's share of a depth.
struct Share<M> {
    new: Vec<(u64, Sim<M>, usize, Step)>,
    faults: Vec<(Fault, usize, Option<Step>)>,
    kinds: HashMap<&'static str, usize>,
    steps: usize,
}

fn expand<M: Machine + Sync>(nodes: &[Node<M>], seen: &[Seen], scope: &Scope) -> Share<M> {
    let mut share = Share {
        new: Vec::new(),
        faults: Vec::new(),
        kinds: HashMap::new(),
        steps: 0,
    };
    let mut local = Seen::default();
    for node in nodes {
        let mut steps = node.sim.steps();
        steps.retain(|step| scope.allows(*step) && scope.has_a_finger(&node.sim, *step));
        // Where time alone leads on, the state it leads to is probed.
        let on = node.sim.settling();
        if !on.is_some_and(|step| steps.contains(&step) && leads_on(&node.sim, step)) {
            for fault in node.sim.probe() {
                share.faults.push((fault, node.index, None));
            }
        }
        for step in steps {
            let mut sim = node.sim.clone();
            share.steps += 1;
            *share.kinds.entry(step.kind()).or_default() += 1;
            let mut faulty = false;
            for event in sim.apply(step) {
                if let Event::Fault(fault) = event {
                    faulty = true;
                    share.faults.push((fault, node.index, Some(step)));
                }
            }
            // What follows a fault proves nothing.
            if faulty && !scope.past_faults {
                continue;
            }
            let key = hash(&sim);
            if !seen[(key % SHARDS as u64) as usize].contains(&key) && local.insert(key) {
                share.new.push((key, sim, node.index, step));
            }
        }
    }
    share
}

/// Whether `step` makes another state of it.
fn leads_on<M: Machine>(sim: &Sim<M>, step: Step) -> bool {
    let mut next = sim.clone();
    next.apply(step);
    hash(&next) != hash(sim)
}

const SHARDS: usize = 64;

pub fn explore<M: Machine + Sync>(scope: &Scope, threads: usize) -> Found {
    let mut found = Found::default();
    let mut seen = vec![Seen::default(); SHARDS];
    // Parent and step of every state, to spell out a path.
    let mut from: Vec<(usize, Option<Step>)> = vec![(0, None)];
    let start = scope.start::<M>();
    let key = hash(&start);
    seen[(key % SHARDS as u64) as usize].insert(key);
    let mut layer = vec![Node {
        sim: start,
        index: 0,
    }];
    while !layer.is_empty() {
        found.layers.push(layer.len());
        let size = layer.len().div_ceil(threads * 4).max(1);
        let work = Mutex::new(layer.chunks(size).enumerate());
        let shares = Mutex::new(Vec::new());
        std::thread::scope(|scoped| {
            for _ in 0..threads {
                scoped.spawn(|| {
                    loop {
                        let next = match work.lock() {
                            Ok(mut work) => work.next(),
                            Err(_) => return,
                        };
                        let Some((order, nodes)) = next else {
                            return;
                        };
                        let share = expand(nodes, &seen, scope);
                        if let Ok(mut shares) = shares.lock() {
                            shares.push((order, share));
                        }
                    }
                });
            }
        });
        let mut shares = shares.into_inner().unwrap_or_default();
        shares.sort_by_key(|(order, _)| *order);
        let mut next = Vec::new();
        for (_, share) in shares {
            found.steps += share.steps;
            for (kind, count) in share.kinds {
                *found.kinds.entry(kind).or_default() += count;
            }
            for (fault, index, step) in share.faults {
                *found.counts.entry(fault).or_default() += 1;
                found
                    .faults
                    .entry(fault)
                    .or_insert_with(|| path(&from, index, step));
            }
            for (key, sim, parent, step) in share.new {
                if seen[(key % SHARDS as u64) as usize].insert(key) {
                    from.push((parent, Some(step)));
                    next.push(Node {
                        sim,
                        index: from.len() - 1,
                    });
                }
            }
        }
        found.depth += 1;
        found.states = from.len();
        layer = next;
        if found.states >= scope.limit {
            // Where a search does not end, this says what grows.
            found.deepest = path(&from, from.len() - 1, None);
            return found;
        }
    }
    found.closed = true;
    found
}

fn path(from: &[(usize, Option<Step>)], mut index: usize, last: Option<Step>) -> Vec<Step> {
    let mut steps: Vec<Step> = last.into_iter().collect();
    while let Some((parent, Some(step))) = from.get(index) {
        steps.push(*step);
        index = *parent;
    }
    steps.reverse();
    steps
}

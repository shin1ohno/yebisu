//! Breadth-first search over every step in every state, until no new state
//! appears. The first path to a fault is therefore a shortest one.
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Mutex,
};

use crate::{
    app::{App, Surface},
    ghost::Fault,
    machine::Machine,
    sim::{Event, Sim},
    step::Step,
    uikit::Timing,
};

/// The part of the world one search covers.
#[derive(Clone, Debug)]
pub struct Scope {
    pub name: String,
    pub app: App,
    pub timing: Timing,
    /// Steps outside it are not taken.
    pub allows: fn(&App, Step, Option<Surface>) -> bool,
    pub surface: Option<Surface>,
    /// Stop after this many states; a search that hits it has not closed.
    pub limit: usize,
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
    /// New states per depth.
    pub layers: Vec<usize>,
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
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

fn expand<M: Machine + Sync>(nodes: &[Node<M>], seen: &[HashSet<u64>], scope: &Scope) -> Share<M> {
    let mut share = Share {
        new: Vec::new(),
        faults: Vec::new(),
        kinds: HashMap::new(),
        steps: 0,
    };
    let mut local = HashSet::new();
    for node in nodes {
        for fault in node.sim.probe() {
            share.faults.push((fault, node.index, None));
        }
        for step in node.sim.steps() {
            if !(scope.allows)(&node.sim.app, step, scope.surface) {
                continue;
            }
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
            if faulty {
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

const SHARDS: usize = 64;

pub fn explore<M: Machine + Sync>(scope: &Scope, threads: usize) -> Found {
    let mut found = Found::default();
    let mut seen = vec![HashSet::new(); SHARDS];
    // Parent and step of every state, to spell out a path.
    let mut from: Vec<(usize, Option<Step>)> = vec![(0, None)];
    let start = Sim::<M>::new(scope.app.clone(), scope.timing);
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

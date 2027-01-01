//! The states of one depth of a search. Most parts of a state are the same in
//! many others: of two million states of the host form the core has 170,000
//! and UIKit 4,500. Each is kept once, so that the largest searches fit.
use std::{
    collections::HashSet,
    hash::{BuildHasherDefault, DefaultHasher, Hash},
    sync::Arc,
};

use crate::{
    app::{App, Spot},
    ghost::Ghost,
    letters::Letters,
    machine::Machine,
    sim::Sim,
    uikit::UiKit,
};

type Known<T> = HashSet<Arc<T>, BuildHasherDefault<DefaultHasher>>;

pub struct Node<M> {
    /// Its place in the list of all states.
    pub index: u32,
    app: Arc<App>,
    uikit: Arc<UiKit>,
    input: Arc<Letters<M>>,
    ghost: Arc<Ghost>,
    maybe_armed: Option<Spot>,
    prefix_waits: Option<Spot>,
    next: Option<char>,
    paste: bool,
    latched: bool,
    armed: bool,
}

impl<M: Machine> Node<M> {
    pub fn sim(&self) -> Sim<M> {
        Sim {
            app: App::clone(&self.app),
            uikit: UiKit::clone(&self.uikit),
            input: Letters::clone(&self.input),
            ghost: Ghost::clone(&self.ghost),
            paste: self.paste,
            latched: self.latched,
            armed: self.armed,
            maybe_armed: self.maybe_armed,
            prefix_waits: self.prefix_waits,
            next: self.next,
        }
    }
}

pub struct Layer<M> {
    pub nodes: Vec<Node<M>>,
    app: Known<App>,
    uikit: Known<UiKit>,
    input: Known<Letters<M>>,
    ghost: Known<Ghost>,
}

fn keep<T: Hash + Eq>(known: &mut Known<T>, part: T) -> Arc<T> {
    if let Some(one) = known.get(&part) {
        return one.clone();
    }
    let part = Arc::new(part);
    known.insert(part.clone());
    part
}

impl<M: Machine> Layer<M> {
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            app: Known::default(),
            uikit: Known::default(),
            input: Known::default(),
            ghost: Known::default(),
        }
    }

    pub fn push(&mut self, sim: Sim<M>, index: u32) {
        let Sim {
            app,
            uikit,
            input,
            ghost,
            paste,
            latched,
            armed,
            maybe_armed,
            prefix_waits,
            next,
        } = sim;
        self.nodes.push(Node {
            index,
            app: keep(&mut self.app, app),
            uikit: keep(&mut self.uikit, uikit),
            input: keep(&mut self.input, input),
            ghost: keep(&mut self.ghost, ghost),
            maybe_armed,
            prefix_waits,
            next,
            paste,
            latched,
            armed,
        });
    }
}

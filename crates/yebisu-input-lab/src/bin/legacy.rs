//! `cargo run --release -p yebisu-input-lab --bin legacy -- <command>`
//!
//! - `explore [surface] [limit]`: the faults of 2c5fd08 with a shortest path
//!   to each;
//! - `show <step> ...`: one run, step by step.
use yebisu_input_lab::{
    app::{App, Surface},
    explore::{Scope, explore},
    legacy::{Legacy, trace},
    sim::Sim,
    step::{Key, Step},
    uikit::Timing,
};

fn allows(_: &App, step: Step, surface: Option<Surface>) -> bool {
    match step {
        Step::TapOpen(open) | Step::Press(Key::Open(open)) => Some(open) == surface,
        _ => true,
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("explore") => search(args),
        Some("show") => show(args),
        _ => eprintln!("legacy explore [surface] [limit] | legacy show <step> ..."),
    }
}

fn search(mut args: impl Iterator<Item = String>) {
    let only = args.next().unwrap_or_default();
    let limit = args
        .next()
        .and_then(|limit| limit.parse().ok())
        .unwrap_or(300_000);
    let threads = std::thread::available_parallelism().map_or(4, usize::from) / 2;
    for surface in Surface::ALL {
        if !only.is_empty() && only != surface.name() {
            continue;
        }
        let scope = Scope {
            name: surface.name().into(),
            app: App::default(),
            timing: Timing::AtOnce,
            allows,
            surface: Some(surface),
            limit,
        };
        let found = explore::<Legacy>(&scope, threads.max(1));
        println!(
            "{:<10} states {:>9} steps {:>10} depth {:>3} closed {}",
            scope.name, found.states, found.steps, found.depth, found.closed
        );
        let mut faults: Vec<_> = found.faults.iter().collect();
        faults.sort();
        for (fault, path) in faults {
            println!("  {} x{}: {path:?}", fault.name(), found.counts[fault]);
        }
    }
}

fn show(args: impl Iterator<Item = String>) {
    let mut sim = Sim::<Legacy>::new(App::default(), Timing::AtOnce);
    for arg in args {
        let Some(step) = trace::step(&arg) else {
            eprintln!("no step {arg:?}");
            return;
        };
        if !sim.steps().contains(&step) {
            println!("(not offered here)");
        }
        let events = sim.apply(step);
        println!("{arg:<24} {events:?}");
        for line in trace::state(&sim) {
            println!("{:24} {line}", "");
        }
    }
    println!("probe: {:?}", sim.probe());
}

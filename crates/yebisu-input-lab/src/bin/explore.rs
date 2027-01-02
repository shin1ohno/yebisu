//! `cargo run --release -p yebisu-input-lab --bin explore surfaces groups limit [mac|once]`
//!
//! `surfaces` and `groups` are comma-separated names, or `all`.
use yebisu_input_lab::{
    app::{App, Surface},
    explore::{Group, Scope, explore},
    fresh::Fresh,
    machine::Machine,
    step::Step,
    uikit::Timing,
};

/// Prints what each step of `path` did.
fn show(scope: &Scope, path: &[Step]) {
    let mut sim = scope.start::<Fresh>();
    for step in path {
        let events = sim.apply(*step);
        println!(
            "    {step:?} -> {events:?} | {:?} uikit {:?}",
            sim.input.describe(&sim.app),
            sim.uikit.holds()
        );
    }
    println!("    probe {:?}", sim.probe());
}

fn pick<T: Copy>(word: &str, all: &[T], name: impl Fn(T) -> String) -> Vec<T> {
    all.iter()
        .copied()
        .filter(|item| word == "all" || word.split(',').any(|word| word == name(*item)))
        .collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let surfaces = args.next().unwrap_or_else(|| "all".into());
    let groups = args.next().unwrap_or_else(|| "all".into());
    let limit = args
        .next()
        .and_then(|limit| limit.parse().ok())
        .unwrap_or(300_000);
    let timing = match args.next().as_deref() {
        Some("mac") => Timing::Queued,
        Some("fast") => Timing::Fast,
        Some("stall") => Timing::Stalled,
        Some("once") => Timing::AtOnce,
        _ => Timing::Pad,
    };
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let scope = Scope {
        name: format!("{surfaces} {groups} {timing:?}"),
        app: App::default(),
        timing,
        groups: pick(&groups, &Group::ALL, |group| {
            format!("{group:?}").to_lowercase()
        }),
        surfaces: pick(&surfaces, &Surface::ALL, |surface| surface.name().into()),
        past_faults: false,
        limit,
    };
    let clock = std::time::Instant::now();
    let found = explore::<Fresh>(&scope, threads);
    println!(
        "{} states {} steps {} depth {} closed {} in {:.1?}",
        scope.name,
        found.states,
        found.steps,
        found.depth,
        found.closed,
        clock.elapsed()
    );
    let mut faults: Vec<_> = found.faults.iter().collect();
    faults.sort();
    for (fault, path) in faults {
        println!("  {} x{}", fault.name(), found.counts[fault]);
        show(&scope, path);
    }
    if !found.closed {
        println!("  deepest");
        show(&scope, &found.deepest);
    }
    println!("  layers {:?}", found.layers);
}

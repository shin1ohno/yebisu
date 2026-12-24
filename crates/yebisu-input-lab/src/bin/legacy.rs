//! `cargo run --release -p yebisu-input-lab --bin legacy -- <command>`
//!
//! - `explore [surface] [limit]`: the faults of 2c5fd08 with a shortest path
//!   to each;
//! - `calm hardware|fast|glass [limit]`: the same at the pace of a person who
//!   types key by key, rolls from key to key or types on the glass;
//! - `show <step> ...`: one run, step by step;
//! - `walks <count> <seed> <longest>` and `outcomes <limit>`: runs for the
//!   comparison with the real application, one JSON line each.
use yebisu_input_lab::{
    app::{App, Surface},
    explore::{Scope, explore},
    legacy::{Legacy, trace, walks},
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
        Some("walks") => {
            let mut number = || args.next().and_then(|word| word.parse::<u64>().ok());
            let (count, seed, longest) = (number(), number(), number());
            print(walks::random(
                usize::try_from(count.unwrap_or(100)).unwrap_or(100),
                seed.unwrap_or(1),
                usize::try_from(longest.unwrap_or(16)).unwrap_or(16),
            ));
        }
        Some("calm") => {
            let hands = args.next().unwrap_or_default();
            let limit = args.next().and_then(|word| word.parse().ok());
            let typist = walks::Typist {
                hardware: hands != "glass",
                one_by_one: hands != "fast",
            };
            for (what, steps) in walks::calm_faults(limit.unwrap_or(20_000), typist) {
                let steps: Vec<_> = steps.into_iter().map(trace::word).collect();
                println!("{what}\n    {}", steps.join(" "));
            }
        }
        Some("outcomes") => {
            let limit = args.next().and_then(|word| word.parse().ok());
            let limit = limit.unwrap_or(20_000);
            print(walks::calm_lines(limit));
            print(walks::outcomes(limit));
        }
        _ => eprintln!("legacy explore | show | walks | outcomes, see the source"),
    }
}

fn print(lines: Vec<String>) {
    for line in lines {
        println!("{line}");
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

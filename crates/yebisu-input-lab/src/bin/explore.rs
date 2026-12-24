//! `cargo run --release -p yebisu-input-lab --bin explore [scope] [limit]`
use yebisu_input_lab::{
    app::{App, Surface},
    explore::{Scope, explore},
    fresh::Fresh,
    step::Step,
    uikit::Timing,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let only = args.next().unwrap_or_default();
    let limit = args
        .next()
        .and_then(|limit| limit.parse().ok())
        .unwrap_or(300_000);
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    for surface in Surface::ALL {
        if !only.is_empty() && only != surface.name() {
            continue;
        }
        let scope = Scope {
            name: surface.name().into(),
            app: App::default(),
            timing: Timing::AtOnce,
            allows: |_, step, surface| match step {
                Step::TapOpen(open) => Some(open) == surface,
                Step::Press(yebisu_input_lab::step::Key::Open(open)) => Some(open) == surface,
                _ => true,
            },
            surface: Some(surface),
            limit,
        };
        let clock = std::time::Instant::now();
        let found = explore::<Fresh>(&scope, threads);
        println!(
            "{:<10} states {:>9} steps {:>10} depth {:>3} closed {} in {:.1?}",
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
            println!("  {} x{}: {path:?}", fault.name(), found.counts[fault]);
        }
        println!("  layers {:?}", found.layers);
    }
}

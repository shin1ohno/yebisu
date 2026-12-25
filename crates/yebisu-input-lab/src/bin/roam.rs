//! `cargo run --release -p yebisu-input-lab --bin roam -- [SECONDS [THREADS [FIRST-SEED [TIMING,...]]]]`
//!
//! Plays random runs of 40 to 200 steps, with every group of events at once
//! and every timing, against the record of what was typed. A run that shows a
//! fault is made as short as it goes. Orders with the same fault and the same
//! kinds of events count as one, and so do two of which one is inside the
//! other. The shortest of each is printed as `replay` takes it. The exit code is 1 if there was any.
use std::{
    collections::BTreeMap,
    process::ExitCode,
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use yebisu_input_lab::{
    fresh::Fresh,
    ghost::Fault,
    roam::{self, Dice, Start},
    step::Step,
    uikit::Timing,
    web::step_name,
};

struct Order {
    start: Start,
    steps: Vec<Step>,
    fault: Option<Fault>,
    seed: u64,
    count: usize,
}

const TIMINGS: [(&str, Timing); 5] = [
    ("ipad", Timing::Pad),
    ("fast", Timing::Fast),
    ("stall", Timing::Stalled),
    ("mac", Timing::Queued),
    ("burst", Timing::Announced),
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, usual: u64| {
        let word = args.get(at).map(|word| word.parse().ok());
        word.flatten().unwrap_or(usual)
    };
    let (seconds, threads, first) = (number(0, 60), number(1, 2), number(2, 0));
    let named = args.get(3).map(String::as_str).unwrap_or("all");
    let timings: Vec<Timing> = TIMINGS
        .into_iter()
        .filter(|(name, _)| named == "all" || named.split(',').any(|word| word == *name))
        .map(|(_, timing)| timing)
        .collect();
    let end = Instant::now() + Duration::from_secs(seconds);
    let next = AtomicU64::new(first);
    let (runs, steps) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let found: Mutex<BTreeMap<String, Order>> = Mutex::default();
    std::thread::scope(|scoped| {
        for _ in 0..threads {
            scoped.spawn(|| {
                while Instant::now() < end {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    let mut dice = Dice::new(!seed);
                    let Some(timing) = dice.pick(&timings) else {
                        return;
                    };
                    let length = 40 + dice.roll(161);
                    let run = roam::random::<Fresh>(seed, timing, length, true);
                    runs.fetch_add(1, Ordering::Relaxed);
                    steps.fetch_add(run.steps.len(), Ordering::Relaxed);
                    if run.fault.is_none() {
                        continue;
                    }
                    let short = roam::shrink(&run);
                    let name = roam::signature(&short);
                    let Ok(mut found) = found.lock() else { return };
                    let known = found.get(&name);
                    let count = known.map_or(0, |order| order.count) + 1;
                    if known.is_none_or(|order| short.steps.len() < order.steps.len()) {
                        let order = Order {
                            start: short.start,
                            steps: short.steps,
                            fault: short.fault,
                            seed,
                            count,
                        };
                        found.insert(name, order);
                    } else if let Some(order) = found.get_mut(&name) {
                        order.count = count;
                    }
                }
            });
        }
    });
    let found = found.into_inner().unwrap_or_default();
    println!(
        "{} runs, {} steps, {} kinds of faulty orders",
        runs.into_inner(),
        steps.into_inner(),
        found.len()
    );
    let mut all: Vec<_> = found.into_iter().collect();
    all.sort_by_key(|(_, order)| (order.steps.len(), std::cmp::Reverse(order.count)));
    // An order with a shorter one inside it has the same cause.
    let mut orders: Vec<(String, Order)> = Vec::new();
    for (name, order) in all {
        let inside = orders.iter_mut().find(|(_, short)| {
            short.fault == order.fault && roam::contains(&order.steps, &short.steps)
        });
        match inside {
            Some((_, short)) => short.count += order.count,
            None => orders.push((name, order)),
        }
    }
    println!(
        "{} are left without those that have a shorter one inside",
        orders.len()
    );
    for (name, order) in &orders {
        let steps: Vec<_> = order.steps.iter().copied().map(step_name).collect();
        println!("{:>7} {name}", order.count);
        println!("        {}: {}", order.start.describe(), steps.join(" "));
        println!("        seed {}", order.seed);
    }
    if orders.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

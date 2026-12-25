//! `cargo run --release -p yebisu-input-lab --bin sweep surfaces size limit ipad|stall|mac|burst|once [seconds] [out.json] [old]`
//!
//! Searches every surface with every combination of `size` groups of events,
//! and reports each fault once with a shortest path to it. The JSON file has
//! one record per search, for the public page.
use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use yebisu_input_lab::{
    app::{App, Surface},
    explore::{Found, Group, Scope, explore},
    fresh::Fresh,
    legacy::Legacy,
    machine::Machine,
    sim::Sim,
    step::Step,
    uikit::Timing,
};

fn combinations(size: usize) -> Vec<Vec<Group>> {
    let mut all = vec![Vec::new()];
    for group in Group::ALL {
        let more: Vec<_> = all
            .iter()
            .filter(|picked: &&Vec<Group>| picked.len() < size)
            .map(|picked| {
                let mut picked = picked.clone();
                picked.push(group);
                picked
            })
            .collect();
        all.extend(more);
    }
    all.retain(|picked| picked.len() == size);
    all
}

fn main() {
    if std::env::args().nth(7).is_some_and(|word| word == "old") {
        run::<Legacy>(true);
    } else {
        run::<Fresh>(false);
    }
}

fn run<M: Machine + Sync>(past_faults: bool) {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let word = |at: usize| args.get(at).map(String::as_str).unwrap_or_default();
    let size = word(1).parse().unwrap_or(3);
    let limit = word(2).parse().unwrap_or(200_000);
    let timing = match word(3) {
        "mac" => Timing::Queued,
        "stall" => Timing::Stalled,
        "burst" => Timing::Announced,
        "once" => Timing::AtOnce,
        _ => Timing::Pad,
    };
    let seconds = word(4).parse().unwrap_or(55);
    let mut scopes = Vec::new();
    for groups in combinations(size) {
        for surface in Surface::ALL {
            if word(0) != "all" && !word(0).split(',').any(|name| name == surface.name()) {
                continue;
            }
            let mut surfaces = vec![surface];
            if surface != Surface::Settings {
                surfaces.push(Surface::Settings);
            }
            // Typing on glass is searched with and without a hardware
            // keyboard next to it, and in a window its keyboard fills.
            let soft = groups.contains(&Group::Soft) && !timing.is_mac();
            let windows: &[(bool, bool)] = if soft {
                &[(true, false), (false, false), (false, true)]
            } else {
                &[(true, false)]
            };
            for &(hardware, tight) in windows {
                if tight && past_faults {
                    // How 2c5fd08 lays such a window out is not ported.
                    continue;
                }
                scopes.push(Scope {
                    name: format!(
                        "{} {groups:?} hardware {hardware} small {tight}",
                        surface.name()
                    ),
                    app: App {
                        hardware,
                        tight,
                        ..App::default()
                    },
                    timing,
                    groups: groups.clone(),
                    surfaces: surfaces.clone(),
                    past_faults,
                    limit,
                });
            }
        }
    }
    let total = scopes.len();
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let queue = Mutex::new(scopes.into_iter());
    let results = Mutex::new((0_usize, 0_usize, 0_usize, 0_usize));
    let faults: Mutex<BTreeMap<(&str, usize, String), String>> = Mutex::default();
    let records = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    std::thread::scope(|scoped| {
        for _ in 0..threads {
            scoped.spawn(|| {
                loop {
                    let next = queue.lock().ok().and_then(|mut queue| queue.next());
                    let Some(scope) = next else { return };
                    if Instant::now() > deadline {
                        return;
                    }
                    let found = explore::<M>(&scope, 1);
                    if let Ok(mut results) = results.lock() {
                        results.0 += 1;
                        results.1 += usize::from(found.closed);
                        results.2 += found.states;
                        results.3 += found.steps;
                    }
                    if let Ok(mut records) = records.lock() {
                        records.push(record(&scope, &found));
                    }
                    for (fault, path) in &found.faults {
                        if let Ok(mut faults) = faults.lock() {
                            faults
                                .entry((fault.name(), path.len(), format!("{path:?}")))
                                .or_insert_with(|| show::<M>(&scope, path));
                        }
                    }
                }
            });
        }
    });
    if let Ok(results) = results.lock() {
        println!(
            "{timing:?}: {} of {total} searches, {} closed, {} states, {} steps",
            results.0, results.1, results.2, results.3
        );
    }
    if !word(5).is_empty()
        && let Ok(records) = records.lock()
        && let Err(error) = std::fs::write(word(5), json!(*records).to_string())
    {
        eprintln!("{}: {error}", word(5));
    }
    if let Ok(faults) = faults.lock() {
        println!("{} faulty paths", faults.len());
        let mut shown: BTreeMap<&str, usize> = BTreeMap::new();
        for ((fault, _, _), trace) in faults.iter() {
            let count = shown.entry(fault).or_default();
            *count += 1;
            if *count <= 4 {
                println!("{fault}\n{trace}");
            }
        }
    }
}

fn record(scope: &Scope, found: &Found) -> Value {
    let faults: BTreeMap<_, _> = found
        .counts
        .iter()
        .map(|(fault, count)| (fault.name(), count))
        .collect();
    json!({
        "surface": scope.surfaces.first().map(|surface| surface.name()),
        "hardware": scope.app.hardware,
        "tight": scope.app.tight,
        "groups": scope.groups.iter().map(|group| format!("{group:?}")).collect::<Vec<_>>(),
        "states": found.states,
        "steps": found.steps,
        "depth": found.depth,
        "closed": found.closed,
        "faults": faults,
        "kinds": found.kinds,
    })
}

fn show<M: Machine>(scope: &Scope, path: &[Step]) -> String {
    let mut sim = Sim::<M>::new(scope.app.clone(), scope.timing);
    let mut text = format!("  in {}\n", scope.name);
    for step in path {
        let events = sim.apply(*step);
        text += &format!(
            "    {step:?} -> {events:?} | {:?} uikit {:?}\n",
            sim.input.describe(&sim.app),
            sim.uikit.holds()
        );
    }
    text + &format!("    probe {:?}\n", sim.probe())
}

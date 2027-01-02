//! `cargo run --release -p yebisu-input-lab --bin sweep surfaces size limit ipad|fast|stall|mac|once [seconds] [out.json] [old]`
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
    if size == 2 {
        all.extend(NAMED.iter().map(|named| named.to_vec()));
    }
    all
}

/// Three or four groups in which a fault was found that no two of them show.
/// They go with the pairs.
const NAMED: &[&[Group]] = &[
    &[Group::Prefix, Group::Compose, Group::Host],
    &[Group::Keys, Group::Compose, Group::Host],
    &[Group::Keys, Group::Compose, Group::Responder],
    &[Group::Held, Group::Keys, Group::Compose],
    &[Group::Held, Group::Compose, Group::Connection],
    &[Group::Compose, Group::Soft, Group::Connection],
    &[Group::Keys, Group::Korean, Group::Host],
    &[Group::Soft, Group::Band, Group::Host],
    &[Group::Option, Group::Soft, Group::Host],
    &[Group::Compose, Group::Responder, Group::Paste],
    &[Group::Accent, Group::Held, Group::Compose],
    &[Group::Accent, Group::Held, Group::Host],
    &[Group::Job, Group::Paste, Group::Korean],
    &[Group::Korean, Group::Soft, Group::Host],
    &[Group::Korean, Group::Soft, Group::Switch],
    &[Group::Accent, Group::Compose, Group::Korean, Group::Soft],
    &[Group::Accent, Group::Compose, Group::Korean, Group::Keys],
];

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
    // `2000000+8000000`: what does not close within the first number of states
    // is searched again up to the second, one search at a time on all threads.
    let mut limits = word(2).split('+').map(str::parse::<usize>);
    let limit = limits.next().and_then(Result::ok).unwrap_or(200_000);
    let again = limits.next().and_then(Result::ok);
    let timing = match word(3) {
        "mac" => Timing::Queued,
        "fast" => Timing::Fast,
        "stall" => Timing::Stalled,
        "once" => Timing::AtOnce,
        _ => Timing::Pad,
    };
    let seconds = word(4).parse().unwrap_or(55);
    let mut scopes = Vec::new();
    for groups in combinations(size) {
        // One language at a time, and Option is Alt or not.
        let tongues: &[Group] = &[Group::Compose, Group::Pinyin, Group::Zhuyin];
        let options = &[Group::Option, Group::Symbol];
        let twice = |one: &[Group]| groups.iter().filter(|group| one.contains(group)).count() > 1;
        if twice(tongues) || twice(options) {
            continue;
        }
        for surface in Surface::ALL {
            if word(0) != "all" && !word(0).split(',').any(|name| name == surface.name()) {
                continue;
            }
            let fills = (0..surface.fields()).any(|field| surface.opens_with(field).is_some());
            if groups.contains(&Group::Filled) && !fills
                || groups.contains(&Group::Job) && !surface.has_a_job()
            {
                continue;
            }
            let mut surfaces = vec![surface];
            // Settings can lie over any other. With three groups that would be
            // more than a machine holds.
            if surface != Surface::Settings && groups.len() < 3 {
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
    let faults: Mutex<BTreeMap<(&str, usize, String), String>> = Mutex::default();
    let done: Mutex<Vec<(Scope, Found)>> = Mutex::default();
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
                    if let Ok(mut done) = done.lock() {
                        done.push((scope, found));
                    }
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_default();
    if let Some(again) = again {
        for (scope, found) in &mut done {
            if found.closed || !found.faults.is_empty() || Instant::now() > deadline {
                continue;
            }
            scope.limit = again;
            *found = explore::<M>(scope, threads);
            println!(
                "{}: {} states, closed {}",
                scope.name, found.states, found.closed
            );
        }
    }
    for (scope, found) in &done {
        for (fault, path) in &found.faults {
            if let Ok(mut faults) = faults.lock() {
                faults
                    .entry((fault.name(), path.len(), format!("{path:?}")))
                    .or_insert_with(|| show::<M>(scope, path));
            }
        }
    }
    let sum =
        |count: fn(&Found) -> usize| done.iter().map(|(_, found)| count(found)).sum::<usize>();
    println!(
        "{timing:?}: {} of {total} searches, {} closed, {} states, {} steps",
        done.len(),
        sum(|found| usize::from(found.closed)),
        sum(|found| found.states),
        sum(|found| found.steps)
    );
    let records: Vec<_> = done
        .iter()
        .map(|(scope, found)| record(scope, found))
        .collect();
    if !word(5).is_empty()
        && let Err(error) = std::fs::write(word(5), json!(records).to_string())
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
    let mut sim = scope.start::<M>();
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

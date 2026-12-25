//! Scenarios through the whole masker, cut anywhere and at any speed.

use super::{
    leak::Planted,
    scenarios::{Scenario, all},
    *,
};

pub(in crate::mask) fn rules() -> Arc<Rules> {
    Arc::new(Rules::load(b"test-key-not-a-secret").unwrap_or_else(|e| panic!("{e}")))
}

type Events = Vec<(Moment, Event)>;

/// Plays writes at their moments, asking every 250 ms, and returns what is
/// stored.
fn play(rules: &Arc<Rules>, cols: u16, rows: u16, writes: &[(u64, Vec<u8>)]) -> Events {
    rules.forget_values();
    let mut masker = Masker::new(rules.clone(), cols, rows);
    let mut out = Vec::new();
    let mut now = 0;
    for (at, bytes) in writes {
        while now + 250 < *at {
            now += 250;
            masker.poll(Moment(now), &mut |at, event| out.push((at, event)));
        }
        now = *at;
        masker.push(Moment(now), Event::Output(bytes.clone()));
        masker.poll(Moment(now), &mut |at, event| out.push((at, event)));
    }
    masker.finish(&mut |at, event| out.push((at, event)));
    assert_eq!(out.len(), writes.len());
    out
}

fn output(events: &Events) -> Vec<u8> {
    events
        .iter()
        .flat_map(|(_, event)| match event {
            Event::Output(bytes) => bytes.clone(),
            _ => Vec::new(),
        })
        .collect()
}

fn check(scenario: &Scenario, events: &Events, how: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    // Half of `tskey-auth-` is a secret of nobody.
    let secrets = scenario
        .secrets
        .iter()
        .map(|secret| match how.contains(" ms at ") {
            true => &secret[t1::public_prefix(secret).min(secret.len())..],
            false => secret,
        });
    let planted = Planted::new(secrets);
    for leak in planted.in_events(scenario.cols, scenario.rows, events) {
        wrong.push(format!(
            "{} ({how}): {} bytes leak at {}",
            scenario.name, leak.bytes, leak.place
        ));
    }
    let shown = String::from_utf8_lossy(&output(events)).into_owned();
    for text in &scenario.keeps {
        if !shown.contains(text) {
            wrong.push(format!(
                "{} ({how}): {text:?} is gone from {shown:?}",
                scenario.name
            ));
        }
    }
    wrong
}

fn report(wrong: Vec<String>) {
    let mut names: Vec<&str> = wrong
        .iter()
        .filter_map(|line| line.split(" (").next())
        .collect();
    names.sort_unstable();
    names.dedup();
    let first: Vec<&String> = names
        .iter()
        .flat_map(|name| {
            wrong
                .iter()
                .filter(move |line| line.starts_with(*name))
                .take(6)
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} failures in {names:?}\n{first:#?}",
        wrong.len()
    );
}

#[test]
fn nothing_leaks_in_one_go() {
    let rules = rules();
    let mut wrong = Vec::new();
    for scenario in all() {
        let events = play(
            &rules,
            scenario.cols,
            scenario.rows,
            &[(0, scenario.bytes())],
        );
        wrong.extend(check(&scenario, &events, "whole"));
        assert_eq!(
            output(&events).len(),
            scenario.bytes().len(),
            "{}",
            scenario.name
        );
    }
    report(wrong);
}

#[test]
fn nothing_leaks_as_it_is_written() {
    let rules = rules();
    let mut wrong = Vec::new();
    for scenario in all() {
        for step in [10, 120, 400] {
            let writes: Vec<_> = (0..).step_by(step).zip(scenario.writes.clone()).collect();
            let events = play(&rules, scenario.cols, scenario.rows, &writes);
            wrong.extend(check(&scenario, &events, &format!("every {step} ms")));
        }
    }
    report(wrong);
}

/// Runs `check` for scenarios on all cores; rules are not shared, because a
/// value found by one run must not help another.
fn each(scenarios: Vec<Scenario>, check: impl Fn(&Arc<Rules>, &Scenario) -> Vec<String> + Sync) {
    let queue = std::sync::Mutex::new(scenarios);
    let wrong = std::sync::Mutex::new(Vec::new());
    let next = || {
        let mut queue = queue.lock().unwrap_or_else(|e| panic!("{e}"));
        queue.pop()
    };
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let rules = rules();
                while let Some(scenario) = next() {
                    let found = check(&rules, &scenario);
                    let mut wrong = wrong.lock().unwrap_or_else(|e| panic!("{e}"));
                    wrong.extend(found);
                }
            });
        }
    });
    report(wrong.into_inner().unwrap_or_else(|e| panic!("{e}")));
}

/// Where a scenario is cut: everywhere, or at `most` places far apart.
fn cuts(scenario: &Scenario, most: usize) -> impl Iterator<Item = usize> {
    let len = scenario.bytes().len();
    (1..len).step_by(len.div_ceil(most).max(1))
}

fn cut(rules: &Arc<Rules>, scenario: &Scenario, most: usize) -> Vec<String> {
    let mut wrong = Vec::new();
    let bytes = scenario.bytes();
    let whole = output(&play(
        rules,
        scenario.cols,
        scenario.rows,
        &[(0, bytes.clone())],
    ));
    for cut in cuts(scenario, most) {
        let writes = [(0, bytes[..cut].to_vec()), (5, bytes[cut..].to_vec())];
        let events = play(rules, scenario.cols, scenario.rows, &writes);
        if output(&events) != whole {
            wrong.push(format!(
                "{} (cut at {cut}): not the same as whole",
                scenario.name
            ));
        }
        wrong.extend(check(scenario, &events, &format!("cut at {cut}")));
    }
    wrong
}

fn paused(rules: &Arc<Rules>, scenario: &Scenario, most: usize) -> Vec<String> {
    let mut wrong = Vec::new();
    let bytes = scenario.bytes();
    for pause in [1_000, 3_000, 9_000] {
        for cut in cuts(scenario, most) {
            let writes = [(0, bytes[..cut].to_vec()), (pause, bytes[cut..].to_vec())];
            let events = play(rules, scenario.cols, scenario.rows, &writes);
            wrong.extend(check(scenario, &events, &format!("{pause} ms at {cut}")));
        }
    }
    wrong
}

fn pausing() -> Vec<Scenario> {
    all()
        .into_iter()
        .filter(|scenario| !scenario.at_once)
        .collect()
}

#[test]
fn nothing_leaks_wherever_output_is_cut() {
    each(all(), |rules, scenario| cut(rules, scenario, 30));
}

#[test]
fn nothing_leaks_when_a_program_pauses_anywhere() {
    each(pausing(), |rules, scenario| paused(rules, scenario, 8));
}

/// Every cut of every scenario; minutes, so by hand:
/// `cargo test --release -p yebisu-recorder every_cut -- --ignored`
#[test]
#[ignore = "takes minutes"]
fn nothing_leaks_at_every_cut() {
    each(all(), |rules, scenario| cut(rules, scenario, usize::MAX));
}

#[test]
#[ignore = "takes minutes"]
fn nothing_leaks_at_every_pause() {
    each(pausing(), |rules, scenario| {
        paused(rules, scenario, usize::MAX)
    });
}

/// Its emulator rests while nothing comes; what stood on the screen still gives
/// a value away that is drawn behind it.
#[test]
fn a_masker_that_rested_knows_its_screen() {
    let mut masker = Masker::new(rules(), 60, 12);
    let mut out = Vec::new();
    let mut keep = |_, event| {
        if let Event::Output(bytes) = event {
            out.extend(bytes);
        }
    };
    let writes = [
        (0, "\x1b[3;1Hsome words\x1b[5;1Hpassword: \x1b[?25l"),
        (30_000, "\x1b[1;1Htop\x1b[5;11HZt4Wn9Lm3Rc6\x1b[7;1Hrest"),
    ];
    for (at, text) in writes {
        assert_eq!(masker.resting.is_some(), at > 0);
        masker.push(Moment(at), Event::Output(text.as_bytes().to_vec()));
        for passed in 0..60 {
            masker.poll(Moment(at + passed * 250), &mut keep);
        }
    }
    assert_eq!(masker.weight(), 0);
    let out = String::from_utf8_lossy(&out);
    assert!(
        out.ends_with("\x1b[5;11H************\x1b[7;1Hrest"),
        "{out:?}"
    );
}

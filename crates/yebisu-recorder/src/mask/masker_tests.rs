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

/// Plays writes and sizes at their moments, and returns what is stored as text.
fn told(cols: u16, rows: u16, events: Vec<(u64, Event)>) -> String {
    let mut masker = Masker::new(rules(), cols, rows);
    let mut out = Vec::new();
    let mut keep = |_, event| {
        if let Event::Output(bytes) = event {
            out.extend(bytes);
        }
    };
    let mut now = 0;
    for (at, event) in events {
        while now + 250 < at {
            now += 250;
            masker.poll(Moment(now), &mut keep);
        }
        now = at;
        masker.push(Moment(now), event);
        masker.poll(Moment(now), &mut keep);
    }
    masker.finish(&mut keep);
    String::from_utf8_lossy(&out).into_owned()
}

fn output_of(text: String) -> Event {
    Event::Output(text.into_bytes())
}

/// The cell that says that its row goes on can come to stand inside of the row:
/// where characters are taken out before it, and on the alternate screen where the
/// terminal gets wider. Erased from right behind that cell, the row ends there.
#[test]
fn a_row_that_was_cut_behind_its_old_end_does_not_go_on() {
    let value = layouts::RANDOM;
    let taken_out = vec![
        (0, output_of(format!("{}tail", "x".repeat(60)))),
        (
            300,
            output_of(format!(
                "\x1b[1;3H\x1b[2P\x1b[1;59H\x1b[K\x1b[2;1H\x1b[Kpassword={value}\r\n"
            )),
        ),
    ];
    let wider = vec![
        (
            0,
            output_of(format!("\x1b[?1049h\x1b[H{}tail", "x".repeat(60))),
        ),
        (300, Event::Size { cols: 90, rows: 12 }),
        (
            600,
            output_of(format!(
                "\x1b[1;61H\x1b[K\x1b[2;1H\x1b[Kpassword={value}\r\n"
            )),
        ),
    ];
    for events in [taken_out, wider] {
        let stored = told(60, 12, events);
        assert!(!stored.contains(value), "{stored:?}");
    }
}

/// Where a wide character was cut at the edge, the emulator would take the letter
/// before the last column away, and no rule knows what is left.
#[test]
fn a_value_over_half_of_a_wide_character_stays_whole() {
    let value = format!("{}x8Q", layouts::RANDOM);
    let rows = "\u{65e5}\u{672c}".repeat(6) + "\r\n";
    let events = vec![
        (0, output_of(format!("\x1b[?1049h\x1b[H{}", rows.repeat(3)))),
        (0, Event::Size { cols: 23, rows: 5 }),
        (0, output_of(format!("\x1b[2;1H{value}\x1b[4;1Hend"))),
    ];
    let stored = told(24, 5, events);
    assert!(
        !stored.contains(&value[..8]) && stored.ends_with("end"),
        "{stored:?}"
    );
}

/// The second row of a broken line was erased, and the terminal gets another width: now
/// the cursor stands right behind the first one, and what comes is in one row with it.
#[test]
fn a_value_behind_a_resize_is_no_part_of_the_word_before_it() {
    let id = format!("{}{}", "AKIA", "Z7Q3R9T5V2X4B6N8");
    let before = "$ see /usr/share/doc/readme and the license\x1b[2;1H\x1b[K";
    for value in [layouts::RANDOM, &id] {
        for colour in ["", "\x1b[1;31m"] {
            for cols in [14, 60] {
                for piece in [4, 64] {
                    let mut events = vec![
                        (0, output_of(before.to_owned())),
                        (3_000, Event::Size { cols, rows: 8 }),
                    ];
                    for (at, part) in value.as_bytes().chunks(piece).enumerate() {
                        let part = String::from_utf8_lossy(part);
                        let colour = if at == 0 { colour } else { "" };
                        let at = 3_000 + at as u64 * 50;
                        events.push((at, output_of(format!("{colour}{part}"))));
                    }
                    events.push((3_600, output_of("\r\n$ ".to_owned())));
                    let stored = told(30, 6, events);
                    assert!(
                        !stored.contains(&value[..8]) && stored.contains("readme"),
                        "{cols} {piece}: {stored:?}"
                    );
                }
            }
        }
    }
}

/// While the cursor stands at the start of its row nothing is being typed there;
/// one line down the same place is the end of the value.
#[test]
fn a_value_waits_for_its_end_wherever_the_cursor_went() {
    let value = "Tr7mQ9xLw3Kd8Vz2Np5RtY6h";
    for late in [0, 130, 260, 390] {
        let events = vec![
            (0, output_of("\x1b[2J\x1b[H$ run\r\n".to_owned())),
            (
                1_050 + late,
                output_of(format!("\u{2502} {}\r", &value[..18])),
            ),
            (
                1_650 + late,
                output_of("\n\x1b7\x1b[10;1Hstatus: 3 files\x1b8".to_owned()),
            ),
            (
                4_950 + late,
                output_of(format!("\x1b[A\x1b[20C{}\r\n", &value[18..])),
            ),
        ];
        let stored = told(60, 12, events);
        assert!(!stored.contains(&value[..8]), "{late}: {stored:?}");
    }
}

/// A folder can have a name like a secret. Only that name is covered: the path
/// above it is that of everything else in the project.
#[test]
fn a_folder_named_like_a_token_hides_nothing_but_itself() {
    let random = "Zq3vK8sWn1TbYx6LrD0mPf5HcJ7uAe2GiO9kQw";
    let github = format!("ghp_{}", &random[..36]);
    let cached = format!("_cacache-{random}");
    let others = "mika/work is mine, /srv/mika/work/lemon-tree/src/main.rs, \
                  projects/lemon-tree is fine, _cacache-old/index, \
                  Library/Application Support/main.rs\r\n";
    for name in [random, &github, &cached] {
        for path in [
            format!("/srv/mika/work/lemon-tree/{name}"),
            format!("/srv/mika/work/lemon-tree/{name}/src"),
            format!("projects/lemon-tree/{name}"),
            format!("/Users/shin/Library/Application Support/{name}/main.rs"),
            format!("token: /srv/mika/work/lemon-tree/{name}"),
        ] {
            let stored = told(
                200,
                24,
                vec![
                    (0, output_of(format!("{path}\r\n"))),
                    (10, Event::Title(path.clone())),
                    (20, output_of(others.to_owned())),
                ],
            );
            assert!(stored.ends_with(others), "{path}: {stored}");
            assert!(!stored.contains(&random[..12]), "{path}: {stored}");
            if !path.starts_with("token") {
                let above = path.split(name).next().unwrap_or_default();
                assert!(stored.starts_with(above), "{path}: {stored}");
            }
        }
    }
}

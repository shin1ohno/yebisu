//! Questions that several agents ask in the same words: how many, by whom,
//! and that nothing else of a fleet changes with them.
use super::*;
use crate::ux_lab::{fleet::Question, world::address};
use std::collections::BTreeMap;

const SEEDS: std::ops::Range<u64> = 0..60;

fn task(seed: u64, repeats: f64) -> Setup {
    make("clear-ten", seed, repeats).unwrap_or_else(|| panic!("no task"))
}

/// Every question of a fleet with its program, its folder and when it comes.
fn asked(setup: &Setup) -> Vec<(String, String, bool, Question)> {
    let mut found = Vec::new();
    for host in &setup.fleet.hosts {
        let mut at = 0;
        for space in &host.spaces {
            for agent in space.tabs.iter().flatten() {
                at += 1;
                let place = (host.name.clone(), address(at));
                let asks = agent
                    .plan
                    .iter()
                    .position(|step| matches!(step, Step::Ask(_)));
                let Some(index) = asks.filter(|_| setup.truth.agents.contains(&place)) else {
                    continue;
                };
                if let Step::Ask(question) = &agent.plan[index] {
                    let words = (agent.app.clone(), space.name.clone());
                    found.push((words.0, words.1, index == 0, question.clone()));
                }
            }
        }
    }
    found
}

/// How many agents ask each question that is asked more than once.
fn groups(setup: &Setup) -> Vec<usize> {
    let mut counts: BTreeMap<(String, Vec<String>, Vec<String>), usize> = BTreeMap::new();
    for (app, _, _, ask) in asked(setup) {
        *counts.entry((app, ask.screen, ask.options)).or_default() += 1;
    }
    let mut counts: Vec<usize> = counts.into_values().filter(|count| *count > 1).collect();
    counts.sort_unstable();
    counts
}

#[test]
fn without_repeats_no_two_ask_the_same() {
    for seed in SEEDS {
        assert!(groups(&task(seed, 0.0)).is_empty(), "{seed}");
        assert_eq!(asked(&task(seed, 0.0)).len(), 13);
    }
}

#[test]
fn the_share_of_repeated_questions_is_the_one_asked_for() {
    for (share, sizes) in [(0.2, vec![3]), (0.3, vec![2, 2]), (0.4, vec![2, 3])] {
        let mut whole = 0;
        for seed in SEEDS {
            let setup = task(seed, share);
            let all = asked(&setup);
            assert_eq!(all.len(), 13, "{seed}");
            // The same kinds as without them, and ten from the start.
            let waiting = all.iter().filter(|(_, _, waits, _)| *waits).count();
            assert_eq!(waiting, 10, "{seed}");
            let kinds = |setup: &Setup, kind: &str| {
                let all = asked(setup);
                all.iter().filter(|(.., ask)| ask.kind == kind).count()
            };
            for kind in ["permission", "question"] {
                assert_eq!(kinds(&setup, kind), kinds(&task(seed, 0.0), kind), "{seed}");
            }
            whole += usize::from(groups(&setup) == sizes);
        }
        // Some fleets have too few agents of one program for a group.
        assert!(whole > 50, "{share}: {whole} of 60");
    }
}

/// Where the folder decides, its name does, and it stands in no question.
#[test]
fn a_command_that_is_wrong_in_one_folder_needs_its_place() {
    let mut split = 0;
    for seed in SEEDS {
        let setup = task(seed, 0.4);
        let Goal::Answer { meant, .. } = &setup.goal else {
            panic!("no answers to give");
        };
        let splits = ["make seed", "./scripts/sync.sh"];
        let places = meant
            .iter()
            .filter(|m| splits.contains(&m.after_reading[0].as_str()));
        let places: Vec<&Meant> = places.collect();
        for of in &places {
            let [_, space] = &of.after_reading[..] else {
                panic!("{of:?}");
            };
            let same = asked(&setup).into_iter();
            let mut same = same.filter(|(_, name, _, ask)| {
                name == space
                    && ask
                        .screen
                        .iter()
                        .any(|row| row.contains(&of.after_reading[0]))
            });
            let (.., ask) = same.next().unwrap_or_else(|| panic!("nobody in {space}"));
            assert!(!ask.screen.iter().any(|row| row.contains(space.as_str())));
            let no = ask.no.map(|no| ask.options[no - 1].clone());
            assert!(of.option == no || of.option.as_ref() == ask.options.first());
        }
        split += usize::from(!places.is_empty());
    }
    assert!((10..50).contains(&split), "{split} of 60");
}

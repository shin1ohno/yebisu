//! The random runs, tried on the input code of 2c5fd08, which has faults.
use yebisu_input_lab::{
    fresh::Fresh,
    legacy::Legacy,
    roam::{Run, contains, play, random, shrink},
    step::{Key, Step},
    uikit::Timing,
};

fn faulty(from: u64) -> Run<Legacy> {
    let runs = (from..).map(|seed| random::<Legacy>(seed, Timing::Pad, 60, true));
    match runs.take(500).find(|run| run.fault.is_some()) {
        Some(run) => run,
        None => panic!("the old code shows no fault"),
    }
}

#[test]
fn the_same_seed_is_the_same_run() {
    for seed in 0..20 {
        let (one, other) = (0, 1);
        let [one, other] = [one, other].map(|_| random::<Fresh>(seed, Timing::Fast, 80, true));
        assert_eq!((one.steps, one.fault), (other.steps, other.fault));
    }
}

#[test]
fn a_fault_is_shown_by_a_short_order_of_its_own() {
    for from in [0, 1000, 2000] {
        let run = faulty(from);
        let short = shrink(&run);
        assert!(short.fault.is_some());
        assert!(short.steps.len() <= run.steps.len());
        // It shows without anything else, and every event in it is needed.
        let again = play::<Legacy>(&short.start, &short.steps);
        assert_eq!((again.fault, &again.steps), (short.fault, &short.steps));
        for at in 0..short.steps.len() {
            let mut fewer = short.steps.clone();
            fewer.remove(at);
            let fewer = play::<Legacy>(&short.start, &fewer);
            let same = fewer.fault == short.fault && fewer.steps.last() == short.steps.last();
            assert!(!same, "{:?} without event {at}", short.steps);
        }
    }
}

#[test]
fn an_order_contains_a_shorter_one_in_its_sequence() {
    let [letter, up, turn] = [
        Step::Press(Key::Letter),
        Step::Lift(Key::Letter),
        Step::Turn,
    ];
    assert!(contains(&[letter, up, turn], &[letter, turn]));
    assert!(contains(&[letter], &[]));
    assert!(!contains(&[letter, turn], &[turn, letter]));
    assert!(!contains(&[letter], &[letter, letter]));
}

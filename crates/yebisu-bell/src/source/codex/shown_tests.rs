use super::*;
use std::path::PathBuf;

const THREAD: &str = "thread";
const FOLDER: &str = "/work";

fn seat(pid: u32, folder: &str) -> Seat {
    Seat {
        pid,
        started: "then".to_owned(),
        folder: Some(PathBuf::from(folder)),
        ..Seat::default()
    }
}

fn shown(before: Before, now: &[Seat]) -> Shown {
    before.shown(THREAD, Path::new(FOLDER), now)
}

#[test]
fn a_question_is_shown_as_long_as_all_are_there_that_were_when_it_asked() {
    let (asks, other) = (seat(1, "/elsewhere"), seat(2, FOLDER));
    let both = vec![asks.clone(), other.clone()];
    let and_new = [both.clone(), vec![seat(3, FOLDER)]].concat();
    assert_eq!(shown(Before::asking(both.clone()), &both), Shown::Surely);
    assert_eq!(shown(Before::asking(both.clone()), &and_new), Shown::Surely);
    // Whichever left, it may have been the one.
    for left in [&both[..1], &both[1..], &and_new[1..]] {
        let before = Before::asking(both.clone());
        assert_eq!(shown(before, left), Shown::Perhaps);
    }
    assert_eq!(shown(Before::asking(both), &[]), Shown::Nowhere);
}

/// A person closes other terminals while an agent works, and goes away.
#[test]
fn one_that_worked_elsewhere_may_leave_during_the_turn() {
    let (works, other) = (seat(1, FOLDER), seat(2, "/elsewhere"));
    let began = || Before::beginning(vec![works.clone(), other.clone()]);
    assert_eq!(shown(began(), std::slice::from_ref(&works)), Shown::Surely);
    assert_eq!(shown(began(), std::slice::from_ref(&other)), Shown::Perhaps);
    // It could have shown any conversation, or this very one.
    let loose = Seat {
        loose: true,
        ..other.clone()
    };
    let named = Seat {
        thread: Some(THREAD.to_owned()),
        ..other.clone()
    };
    let nameless = Seat {
        folder: None,
        ..other
    };
    for left in [loose, named, nameless] {
        let before = Before::beginning(vec![works.clone(), left]);
        assert_eq!(shown(before, std::slice::from_ref(&works)), Shown::Perhaps);
    }
}

#[test]
fn a_folder_alone_proves_nothing() {
    let now = [seat(1, FOLDER)];
    assert_eq!(shown(Before::unknown(), &now), Shown::Perhaps);
    assert_eq!(shown(Before::unproven(now.to_vec()), &now), Shown::Perhaps);
    assert_eq!(shown(Before::asking(Vec::new()), &now), Shown::Perhaps);
}

#[test]
fn a_new_program_that_names_the_thread_shows_it() {
    let named = Seat {
        thread: Some(THREAD.to_owned()),
        ..seat(3, "/anywhere")
    };
    let now = [seat(2, FOLDER), named.clone()];
    let before = Before::unproven(vec![seat(1, FOLDER), seat(2, FOLDER)]);
    assert_eq!(shown(before, &now), Shown::Surely);
    // It was there when the terminal that asked was closed.
    let before = Before::unproven(vec![seat(1, FOLDER), seat(2, FOLDER), named]);
    assert_eq!(shown(before, &now), Shown::Perhaps);
}

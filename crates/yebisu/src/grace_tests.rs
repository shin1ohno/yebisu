//! The grace's state alone (`grace.rs`); `background_grace_tests.rs` drives
//! it through the app's lifecycle.
use super::*;
use std::{cell::Cell, rc::Rc};

/// A task that counts its own end.
struct Counted(Rc<Cell<u32>>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn at(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds)
}

/// Marks hold `generation` running every second after `from` up to `to`.
fn run<T>(grace: &mut Grace<T>, generation: u64, from: u64, to: u64) {
    for second in from + 1..=to {
        assert!(
            grace.seen(generation, at(second)),
            "hold {generation} ended"
        );
    }
}

/// Holds at `seconds`; the hold's generation.
fn hold(grace: &mut Grace<()>, seconds: u64) -> u64 {
    match grace.background(at(seconds), || Some(())) {
        Leave::Hold(generation) => generation,
        leave => panic!("not held: {leave:?}"),
    }
}

#[test]
fn a_granted_background_holds_once_and_ends_its_task_at_active() {
    let ended = Rc::new(Cell::new(0));
    let mut grace = Grace::default();
    let task = Counted(Rc::clone(&ended));
    assert_eq!(grace.background(at(0), || Some(task)), Leave::Hold(1));
    assert!(grace.holding());
    let mut asked = false;
    assert_eq!(
        grace.background(at(1), || {
            asked = true;
            None
        }),
        Leave::Held
    );
    assert!(!asked, "a second Background asked for more time");
    assert_eq!(ended.get(), 0);
    assert!(grace.seen(1, at(3)));
    assert_eq!(grace.active(at(5)), Return::Within);
    assert_eq!(ended.get(), 1, "the task outlived the return");
    assert!(!grace.holding());
}

#[test]
fn a_refused_background_releases_until_active() {
    let mut grace: Grace<Counted> = Grace::default();
    assert_eq!(grace.background(at(0), || None), Leave::Release);
    let mut asked = false;
    let again = grace.background(at(1), || {
        asked = true;
        None
    });
    assert_eq!(again, Leave::Release);
    assert!(!asked, "a released Background asked again");
    assert_eq!(grace.active(at(2)), Return::AsBefore);
    assert_eq!(grace.active(at(3)), Return::AsBefore);
}

#[test]
fn the_current_timer_gives_the_task_back_once() {
    let ended = Rc::new(Cell::new(0));
    let mut grace = Grace::default();
    let task = Counted(Rc::clone(&ended));
    let Leave::Hold(generation) = grace.background(at(0), || Some(task)) else {
        panic!("not held");
    };
    run(&mut grace, generation, 0, 20);
    let task = grace.expire(generation, at(20));
    assert!(task.is_some(), "the timer kept the links");
    assert_eq!(ended.get(), 0, "the task ended before the links went");
    drop(task);
    assert_eq!(ended.get(), 1);
    assert!(grace.expire(generation, at(21)).is_none());
    assert_eq!(grace.background(at(22), || None::<Counted>), Leave::Release);
    assert_eq!(grace.active(at(30)), Return::AsBefore);
}

#[test]
fn a_timer_after_active_or_of_an_earlier_hold_is_ignored() {
    let mut grace = Grace::default();
    let Leave::Hold(first) = grace.background(at(0), || Some(())) else {
        panic!("not held");
    };
    assert!(grace.seen(first, at(3)));
    assert_eq!(grace.active(at(5)), Return::Within);
    assert!(grace.expire(first, at(20)).is_none(), "fired after Active");
    let Leave::Hold(second) = grace.background(at(10), || Some(())) else {
        panic!("not held");
    };
    assert_ne!(first, second);
    assert!(
        grace.expire(first, at(20)).is_none(),
        "an earlier hold's timer ended this one"
    );
    assert!(grace.holding());
    run(&mut grace, second, 10, 30);
    assert!(grace.expire(second, at(30)).is_some());
}

#[test]
fn an_overdue_timer_leaves_the_links_to_the_return() {
    let mut grace = Grace::default();
    let Leave::Hold(generation) = grace.background(at(0), || Some(())) else {
        panic!("not held");
    };
    assert!(grace.expire(generation, at(30)).is_none());
    assert!(grace.holding(), "the overdue timer gave the links up");
    assert_eq!(grace.active(at(31)), Return::Late);
}

#[test]
fn a_return_after_the_grace_or_with_the_clock_set_back_is_late() {
    let mut grace = Grace::default();
    let generation = hold(&mut grace, 10);
    for second in 11..=30 {
        assert!(grace.seen(generation, at(second)));
    }
    assert_eq!(grace.active(at(30)), Return::Within);
    let generation = hold(&mut grace, 10);
    for second in 11..=31 {
        assert!(grace.seen(generation, at(second)));
    }
    assert_eq!(grace.active(at(31)), Return::Late);
    hold(&mut grace, 10);
    assert_eq!(grace.active(at(5)), Return::Late);
}

/// Contract change item 3: the system may end the background time before
/// the grace and suspend the app; the marks tell, and only the current
/// hold's marks count.
#[test]
fn a_hold_the_app_stopped_running_in_is_stalled() {
    let mut grace = Grace::default();
    let generation = hold(&mut grace, 0);
    assert!(grace.seen(generation, at(1)));
    assert!(grace.seen(generation, at(2)));
    assert_eq!(grace.active(at(10)), Return::Stalled, "no mark for 8 s");
    // The first mark after the suspension runs as the app comes back,
    // before the Active, and still tells.
    let generation = hold(&mut grace, 20);
    assert!(grace.seen(generation, at(21)));
    assert!(grace.seen(generation, at(29)));
    assert_eq!(grace.active(at(29)), Return::Stalled);
    // A mark every second keeps a return within the grace.
    let earlier = generation;
    let generation = hold(&mut grace, 40);
    assert!(
        !grace.seen(earlier, at(41)),
        "an earlier hold's mark counted"
    );
    for second in 41..=55 {
        assert!(grace.seen(generation, at(second)));
    }
    assert_eq!(grace.active(at(55)), Return::Within);
    assert!(
        !grace.seen(generation, at(56)),
        "a mark after the return counted"
    );
    assert!(Return::Stalled.reopens_forwards());
    assert!(Return::Late.reopens_forwards());
    assert!(!Return::Within.reopens_forwards());
    assert!(!Return::AsBefore.reopens_forwards());
}

#[test]
fn disconnected_ends_the_hold_and_its_task() {
    let ended = Rc::new(Cell::new(0));
    let mut grace = Grace::default();
    let task = Counted(Rc::clone(&ended));
    let Leave::Hold(generation) = grace.background(at(0), || Some(task)) else {
        panic!("not held");
    };
    grace.release();
    assert_eq!(ended.get(), 1);
    assert!(grace.expire(generation, at(20)).is_none());
    assert_eq!(grace.active(at(21)), Return::AsBefore);
}

/// Review B2: the system cut the grace short, and as the app comes back the
/// grace's timer runs before the Active: with no mark since the app stopped,
/// or after the first mark found the gap, it leaves the links to the
/// return, which reopens the port forwards.
#[test]
fn a_timer_after_the_app_stopped_leaves_the_links_to_the_return() {
    let mut grace = Grace::default();
    let generation = hold(&mut grace, 0);
    run(&mut grace, generation, 0, 4);
    assert!(
        grace.expire(generation, at(25)).is_none(),
        "no mark since 4 s"
    );
    assert!(grace.holding(), "the timer gave the links up");
    assert_eq!(grace.active(at(25)), Return::Late);
    let generation = hold(&mut grace, 30);
    run(&mut grace, generation, 30, 34);
    assert!(grace.seen(generation, at(50)));
    assert!(grace.expire(generation, at(50)).is_none(), "the mark's gap");
    assert_eq!(grace.active(at(50)), Return::Stalled);
}

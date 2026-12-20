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
    assert_eq!(grace.active(at(5)), Return::Held { late: false });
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
    assert_eq!(grace.active(at(5)), Return::Held { late: false });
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
    assert_eq!(grace.active(at(31)), Return::Held { late: true });
}

#[test]
fn a_return_after_the_grace_or_with_the_clock_set_back_is_late() {
    let mut grace = Grace::default();
    grace.background(at(10), || Some(()));
    assert_eq!(grace.active(at(30)), Return::Held { late: false });
    grace.background(at(10), || Some(()));
    assert_eq!(grace.active(at(31)), Return::Held { late: true });
    grace.background(at(10), || Some(()));
    assert_eq!(grace.active(at(5)), Return::Held { late: true });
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

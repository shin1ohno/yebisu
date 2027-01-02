//! Pulling the sidebar's list down opens search, and nothing else does.
use yebisu_parity::jump::{PULL, Pull};

fn pulled(at_top: bool, moves: &[f32]) -> Pull {
    let mut pull = Pull::default();
    pull.begin(at_top);
    for dy in moves {
        pull.moved(*dy);
    }
    pull
}

#[test]
fn a_pull_past_the_line_opens_search_when_it_lets_go() {
    let mut pull = pulled(true, &[20.0, 20.0, PULL - 40.0]);
    assert!(pull.ready());
    assert!(pull.end());
    assert!(!pull.end(), "one pull opens search once");
}

#[test]
fn a_short_pull_or_one_taken_back_opens_nothing() {
    assert!(!pulled(true, &[PULL - 1.0]).end());
    assert!(!pulled(true, &[PULL + 20.0, -30.0]).end());
    let mut cancelled = pulled(true, &[PULL + 20.0]);
    cancelled.cancel();
    assert!(!cancelled.end());
}

/// Scrolling back to the top of a long list is not a pull, however far.
#[test]
fn a_list_that_was_not_at_its_top_only_scrolls() {
    let mut pull = pulled(false, &[400.0]);
    assert!(!pull.shown() && !pull.ready());
    assert!(!pull.end());
}

/// A list coasts after the finger left; that is no finger.
#[test]
fn coasting_after_the_finger_left_opens_nothing() {
    let mut pull = pulled(true, &[30.0]);
    assert!(!pull.end());
    pull.moved(500.0);
    assert!(!pull.shown());
    assert!(!pull.end());
}

#[test]
fn the_list_says_it_is_pulled_and_when_letting_go_is_enough() {
    let mut pull = Pull::default();
    pull.begin(true);
    assert!(!pull.moved(4.0));
    assert!(pull.moved(10.0), "now it shows");
    assert!(pull.shown() && !pull.ready());
    assert!(pull.moved(PULL), "now letting go opens search");
    assert!(!pull.moved(f32::NAN));
    assert!(pull.ready());
}

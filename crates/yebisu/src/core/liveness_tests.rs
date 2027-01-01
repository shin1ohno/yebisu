//! When a question to a Herdr 2 link that got no answer is asked again.
use super::answered;
use std::cell::Cell;

/// The questions asked of a link that receives `bytes` during each and
/// answers the `answers`th, and what that says of it.
fn asked(bytes: &[u64], answers: usize, lost: bool) -> (usize, bool) {
    let (count, heard) = (Cell::new(0), Cell::new(0));
    let alive = answered(
        || {
            heard.set(heard.get() + bytes.get(count.get()).copied().unwrap_or_default());
            count.set(count.get() + 1);
            count.get() == answers
        },
        || lost,
        || heard.get(),
    );
    (count.get(), alive)
}

#[test]
fn issue_2057_a_link_that_still_receives_is_asked_again() {
    assert_eq!(asked(&[1000, 1000], 3, false), (3, true));
    assert_eq!(asked(&[], 1, false), (1, true), "an answer is enough");
    assert_eq!(asked(&[], 2, false), (1, false), "silent all along");
    assert_eq!(asked(&[1000], 9, false), (2, false), "silent since");
    assert_eq!(asked(&[1000], 2, true), (1, false), "lost");
}

//! What of a touch or a click is the deck's, and what nobody gets.
use super::*;

/// What is swallowed of `all`, heard at `now`.
fn heard_at(sequence: &mut Sequence, all: &[Heard], now: Instant) -> Vec<bool> {
    all.iter().map(|heard| sequence.hear(*heard, now)).collect()
}

fn heard(sequence: &mut Sequence, all: &[Heard]) -> Vec<bool> {
    heard_at(sequence, all, Instant::now())
}

#[test]
fn the_click_of_a_touch_is_known_as_one() {
    let mut sequence = Sequence::default();
    heard(&mut sequence, &[Heard::TouchBegan, Heard::Down]);
    assert!(sequence.is_touch());
    heard(&mut sequence, &[Heard::Up]);
    assert!(!sequence.is_touch());
    // One that was claimed or became a pan makes no click.
    for next in [Heard::Touch, Heard::Pan] {
        heard(&mut sequence, &[Heard::TouchBegan, next, Heard::Down]);
        assert!(!sequence.is_touch(), "{next:?}");
        heard(&mut sequence, &[Heard::Up]);
    }
}

#[test]
fn what_began_on_a_closed_deck_reaches_nothing_until_it_ends() {
    use Heard::{Down, Held, Move, Notch, Pan, Touch, TouchBegan, Up, Wheel};
    use TouchPhase::{Ended, Moved, Started};
    let now = Instant::now();
    let later = now + GUARD;
    for (before, claimed, after) in [
        (&[TouchBegan][..], false, &[Held, Down, Up][..]),
        (&[TouchBegan][..], true, &[Touch, Touch][..]),
        // A pan goes on, and coasts.
        (&[TouchBegan, Pan][..], false, &[Pan, Pan, Pan][..]),
        (&[Down][..], false, &[Move, Up][..]),
        // So does a trackpad's scroll.
        (
            &[Wheel(Started)][..],
            false,
            &[Wheel(Moved), Wheel(Ended)][..],
        ),
        (&[Notch][..], false, &[Notch, Notch][..]),
    ] {
        let mut sequence = Sequence::default();
        heard_at(&mut sequence, before, now);
        sequence.muffle(claimed, now);
        let swallowed = heard_at(&mut sequence, after, now);
        assert!(swallowed.iter().all(|one| *one), "{before:?} {after:?}");
        // The next one is the app's again.
        let next = [
            TouchBegan,
            Held,
            Pan,
            Down,
            Move,
            Up,
            Wheel(Started),
            Wheel(Moved),
            Notch,
        ];
        let next = heard_at(&mut sequence, &next, later);
        assert!(next.iter().all(|one| !one), "{before:?}: {next:?}");
    }
    // Nothing was down: nothing is swallowed.
    let mut sequence = Sequence::default();
    sequence.muffle(false, now);
    let next = heard_at(&mut sequence, &[Move, Down, Move, Up], later);
    assert!(next.iter().all(|one| !one));
}

/// The second tap or click of two on Close, to its end.
#[test]
fn what_begins_right_after_the_close_was_meant_for_the_deck() {
    let now = Instant::now();
    let (soon, later) = (now + GUARD / 2, now + GUARD * 2);
    for (began, ended) in [
        (&[Heard::TouchBegan][..], &[Heard::Down, Heard::Up][..]),
        (&[Heard::Down][..], &[Heard::Move, Heard::Up][..]),
    ] {
        let mut sequence = Sequence::default();
        sequence.muffle(false, now);
        assert_eq!(heard_at(&mut sequence, began, soon), [true]);
        let end = heard_at(&mut sequence, ended, later);
        assert!(end.iter().all(|one| *one), "{began:?}");
        assert_eq!(heard_at(&mut sequence, began, later), [false]);
        // Unless the deck is there again.
        sequence.muffle(false, now);
        sequence.opened();
        assert_eq!(heard_at(&mut sequence, began, soon), [false]);
    }
}

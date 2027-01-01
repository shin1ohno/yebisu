//! What of a touch or a click is the deck's, and what nobody gets.
use super::*;

fn heard(sequence: &mut Sequence, all: &[Heard]) -> Vec<bool> {
    all.iter().map(|heard| sequence.hear(*heard)).collect()
}

#[test]
fn the_click_of_a_touch_is_known_as_one() {
    let mut sequence = Sequence::default();
    sequence.hear(Heard::TouchBegan);
    sequence.hear(Heard::Down);
    assert!(sequence.is_touch());
    sequence.hear(Heard::Up);
    assert!(!sequence.is_touch());
    // One that was claimed or became a pan makes no click.
    for next in [Heard::Touch, Heard::Pan] {
        heard(&mut sequence, &[Heard::TouchBegan, next, Heard::Down]);
        assert!(!sequence.is_touch(), "{next:?}");
        sequence.hear(Heard::Up);
    }
}

#[test]
fn what_began_on_a_closed_deck_reaches_nothing_until_it_ends() {
    use Heard::{Down, Held, Move, Pan, Touch, TouchBegan, Up};
    for (before, claimed, after) in [
        (&[TouchBegan][..], false, &[Held, Down, Up][..]),
        (&[TouchBegan][..], true, &[Touch, Touch][..]),
        // A pan goes on, and coasts.
        (&[TouchBegan, Pan][..], false, &[Pan, Pan, Pan][..]),
        (&[Down][..], false, &[Move, Up][..]),
    ] {
        let mut sequence = Sequence::default();
        heard(&mut sequence, before);
        sequence.muffle(claimed);
        let swallowed = heard(&mut sequence, after);
        assert!(swallowed.iter().all(|one| *one), "{before:?} {after:?}");
        // The next one is the app's again.
        let next = heard(&mut sequence, &[TouchBegan, Held, Pan, Down, Move, Up]);
        assert!(next.iter().all(|one| !one), "{before:?}: {next:?}");
    }
    // Nothing was down: nothing is swallowed.
    let mut sequence = Sequence::default();
    sequence.muffle(false);
    let next = heard(&mut sequence, &[Move, Down, Move, Up]);
    assert!(next.iter().all(|one| !one));
}

use super::{Kept, Stand, kept};
use crate::model::Moment;

fn piece(old: std::ops::Range<u32>, new: std::ops::Range<u32>) -> Kept {
    Kept { old, new }
}

#[test]
fn common_pieces_are_found_in_order() {
    assert_eq!(kept("abc", "abc"), [piece(0..3, 0..3)]);
    assert_eq!(kept("1 B wait", "20 B wait"), [piece(1..8, 2..9)]);
    assert_eq!(
        kept("5s fetching layer 7 of 9", "61s fetching layer 82 of 9"),
        [piece(1..18, 2..19), piece(19..24, 21..26)]
    );
    assert_eq!(kept("abc", "xyz"), []);
    assert_eq!(kept("", "xyz"), []);
}

#[test]
fn no_piece_is_claimed_that_is_not_there() {
    let mut dice = super::super::play::Dice(0x0f1e_2d3c_4b5a_6978);
    let words = ["ab", "手順", "12", "layer ", "x", "of", " "];
    for _ in 0..5_000 {
        let mut text = || -> String {
            let count = dice.roll(12);
            (0..count).map(|_| words[dice.roll(words.len())]).collect()
        };
        let (old, new) = (text(), text());
        let (mut old_end, mut new_end) = (0, 0);
        for Kept { old: a, new: b } in kept(&old, &new) {
            let cut = |text: &str, at: &std::ops::Range<u32>| {
                text.as_bytes()[at.start as usize..at.end as usize].to_vec()
            };
            assert_eq!(cut(&old, &a), cut(&new, &b), "{old:?} {new:?}");
            assert!(a.start >= old_end && b.start >= new_end, "{old:?} {new:?}");
            (old_end, new_end) = (a.end, b.end);
        }
    }
}

#[test]
fn a_text_keeps_its_time_while_its_neighbour_changes() {
    let texts = ["1 B wait for it", "20 B wait for it", "300 B wait for it"];
    let mut stand = Stand::new(texts[0], Moment(0));
    for at in 1..3 {
        let same = kept(texts[at - 1], texts[at]);
        let now = Moment(at as u64 * 50);
        // Only the number goes, and it did not stand for long.
        assert!(!stand.ends(&same, now, 100), "{at}");
        assert!(stand.ends(&same, now, 50), "{at}");
        stand = stand.follow(&same, texts[at], now, false);
    }
    // Now the words go: they stood since the beginning.
    let gone = kept(texts[2], "done");
    assert!(stand.ends(&gone, Moment(120), 100));
    assert!(!stand.ends(&gone, Moment(120), 130));
    assert_eq!(stand.oldest(), Moment(0));
}

#[test]
fn what_is_written_does_not_count_again() {
    let mut stand = Stand::new("wait for it", Moment(0));
    stand.write_before(Moment(10));
    assert!(!stand.ends(&[], Moment(500), 100));
    let grown = kept("wait for it", "wait for it all");
    let stand = stand.follow(&grown, "wait for it all", Moment(500), false);
    // The new words alone have not stood long enough.
    assert!(!stand.ends(&[], Moment(550), 100));
    assert!(stand.ends(&[], Moment(650), 100));
}

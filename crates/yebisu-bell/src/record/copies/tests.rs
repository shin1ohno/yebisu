use super::*;
use yebisu_bell_core::{
    id::{Epoch, QuestionId},
    record::Event,
};

fn line(seq: u64, event: Event) -> Line {
    Line {
        seq,
        at_ms: seq * 10,
        mono_ms: seq,
        epoch: Epoch::from_bytes([1; 16]),
        event,
    }
}

fn resumed(seq: u64) -> Line {
    let question = QuestionId::from_bytes([1; 16]);
    line(
        seq,
        Event::Resumed {
            question,
            seen_ms: 0,
        },
    )
}

fn seqs(lines: &[Line]) -> Vec<u64> {
    lines.iter().map(|line| line.seq).collect()
}

#[test]
fn a_hub_keeps_nothing() {
    let copies = Copies::default();
    copies.written([resumed(1)]);
    assert!(copies.next(0, 10).is_empty());
}

#[test]
fn lines_wait_in_order_until_the_hub_has_them() {
    let copies = Copies::default();
    let newest = copies.newest();
    copies.begin(vec![resumed(1)]);
    copies.written([line(2, Event::Stop {}), resumed(3), resumed(4), resumed(5)]);
    assert_eq!(*newest.borrow(), 5);
    assert_eq!(seqs(&copies.next(0, 2)), [1, 3]);
    assert_eq!(seqs(&copies.next(3, 9)), [4, 5]);
    copies.taken(3);
    assert_eq!(seqs(&copies.next(0, 9)), [4, 5]);
    copies.forget_before(50);
    assert_eq!(seqs(&copies.next(0, 9)), [5]);
}

#[test]
fn a_hub_that_never_comes_costs_a_bounded_amount() {
    let copies = Copies::default();
    copies.begin(Vec::new());
    copies.written((1..=2 * MAX_LINES as u64).map(resumed));
    let kept = copies.next(0, usize::MAX);
    assert_eq!((kept.len(), kept[0].seq), (MAX_LINES, MAX_LINES as u64 + 1));
}

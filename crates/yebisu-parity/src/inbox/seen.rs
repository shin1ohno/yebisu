//! What is unread, by herdr-app's docs/labels.md: on Herdr 2 an agent is
//! unread when its turn is above the last turn a person looked at. A missing
//! label is not 0; then this iPad's own mark decides. Without turns a finish
//! nobody watched is unread, and on Herdr 1 the daemon's Done is.
use super::{Herdr, ReadMark, Report, Word};

/// A changed answer: the mark to keep, and the label value to write.
pub(super) struct Answer {
    pub(super) mark: Option<ReadMark>,
    pub(super) write: Option<u64>,
}

/// The last turn a person read: the label, or this iPad's mark when the host
/// sends no label or still sends the one the mark was made against.
fn seen(report: &Report, mark: Option<&ReadMark>) -> Option<u64> {
    let label = report.seen_turn;
    mark.filter(|mark| label.is_none() || mark.label == label)
        .and_then(|mark| mark.turn)
        .or(label)
}

/// Whether nobody read its last stop, whatever it does now.
fn behind(report: &Report, mark: Option<&ReadMark>) -> bool {
    match (report.key.herdr, report.turn) {
        (Herdr::One, _) => mark.map_or(report.word == Word::Done, |mark| mark.unread),
        (Herdr::Two, Some(turn)) => seen(report, mark).is_some_and(|seen| turn > seen),
        (Herdr::Two, None) => mark.is_some_and(|mark| mark.unread),
    }
}

/// Whether the row has the unread dot.
pub(super) fn unread(report: &Report, mark: Option<&ReadMark>) -> bool {
    report.word.calm() && behind(report, mark)
}

/// The mark that holds for `report`, from the one that held for `prev`.
pub(super) fn carry(
    prev: Option<&Report>,
    mark: Option<ReadMark>,
    report: &Report,
    epoch: &str,
    looking: bool,
) -> Option<ReadMark> {
    match (report.key.herdr, report.turn) {
        // A later change makes the mark old. The daemon turns Done into Idle
        // when a client shows it, without a new number: that is a look too.
        (Herdr::One, _) => mark.filter(|mark| {
            let acknowledged =
                prev.is_some_and(|prev| prev.word == Word::Done) && report.word == Word::Idle;
            mark.seq == report.seq && !(mark.unread && acknowledged)
        }),
        (Herdr::Two, Some(turn)) => with_turn(prev, mark, report, turn, epoch),
        (Herdr::Two, None) => without_turn(prev, mark, report, epoch, looking),
    }
}

fn with_turn(
    prev: Option<&Report>,
    mark: Option<ReadMark>,
    report: &Report,
    turn: u64,
    epoch: &str,
) -> Option<ReadMark> {
    // A mark above the turn is about an older terminal at this address.
    let mark = mark.filter(|mark| mark.turn.is_none_or(|read| read <= turn));
    let next = match (report.seen_turn, mark) {
        // The label decides, unless our own write is still on its way.
        (Some(label), mark) => {
            mark.filter(|mark| mark.label == Some(label) && mark.turn.is_some_and(|t| t != label))?
        }
        (None, Some(mark)) if mark.turn.is_some() => mark,
        // The first look at a terminal without the label is not news. A
        // label that went away still counts.
        (None, mark) => {
            let label = prev.and_then(|prev| prev.seen_turn);
            let read = if mark.is_some_and(|mark| mark.unread) {
                turn.saturating_sub(1)
            } else {
                label.unwrap_or(turn).min(turn)
            };
            ReadMark {
                turn: Some(read),
                label,
                ..ReadMark::new(&report.key, epoch)
            }
        }
    };
    Some(ReadMark {
        unread: false,
        ..next
    })
}

fn without_turn(
    prev: Option<&Report>,
    mark: Option<ReadMark>,
    report: &Report,
    epoch: &str,
    looking: bool,
) -> Option<ReadMark> {
    let busy = |word| matches!(word, Word::Blocked | Word::Working);
    let unread = if busy(report.word) {
        false
    } else if prev.is_some_and(|prev| busy(prev.word)) {
        // Also a failure: it is unread once the agent is calm again.
        !looking
    } else {
        match prev {
            // Its turn is missing only now: what it said holds.
            Some(prev) => behind(prev, mark.as_ref()),
            None => mark.as_ref().is_some_and(|mark| mark.unread),
        }
    };
    // Keep the last turn read for when turns come back.
    let read = mark.or_else(|| {
        let label = prev.and_then(|prev| prev.seen_turn)?;
        Some(ReadMark {
            turn: Some(label),
            label: Some(label),
            ..ReadMark::new(&report.key, epoch)
        })
    });
    let next = ReadMark {
        unread,
        ..read.unwrap_or_else(|| ReadMark::new(&report.key, epoch))
    };
    (unread || next.turn.is_some()).then_some(next)
}

/// Marks it read; `None` when there is nothing to do. A look at the screen
/// (`looked`) also gives a terminal without the label its first one.
pub(super) fn read(
    report: &Report,
    mark: Option<&ReadMark>,
    epoch: &str,
    looked: bool,
) -> Option<Answer> {
    let new = ReadMark::new(&report.key, epoch);
    match (report.key.herdr, report.turn) {
        (Herdr::One, _) => behind(report, mark).then_some(Answer {
            mark: Some(ReadMark {
                seq: report.seq,
                ..new
            }),
            write: None,
        }),
        (Herdr::Two, Some(turn)) => {
            let low = |seen: Option<u64>| seen.is_none_or(|seen| seen < turn);
            let raise = low(seen(report, mark)) || (looked && low(report.seen_turn));
            raise.then_some(Answer {
                mark: Some(ReadMark {
                    turn: Some(turn),
                    label: report.seen_turn,
                    ..new
                }),
                write: Some(turn),
            })
        }
        (Herdr::Two, None) => behind(report, mark).then_some(Answer {
            mark: None,
            write: None,
        }),
    }
}

/// Marks a calm, read agent unread: the turn before the last one is what a
/// person saw. `None` when nothing has finished yet or it is unread already.
pub(super) fn mark_unread(report: &Report, mark: Option<&ReadMark>, epoch: &str) -> Option<Answer> {
    if !report.word.calm() || behind(report, mark) {
        return None;
    }
    let new = ReadMark::new(&report.key, epoch);
    match (report.key.herdr, report.turn) {
        (Herdr::Two, Some(turn)) => {
            let before = turn.checked_sub(1)?;
            Some(Answer {
                mark: Some(ReadMark {
                    turn: Some(before),
                    label: report.seen_turn,
                    ..new
                }),
                write: Some(before),
            })
        }
        (Herdr::One, _) if report.seq == 0 => None,
        (Herdr::One | Herdr::Two, _) => Some(Answer {
            mark: Some(ReadMark {
                seq: report.seq,
                unread: true,
                ..new
            }),
            write: None,
        }),
    }
}

use super::*;
use crate::{
    model::{Origin, Place, Record, TerminalUid},
    report::session::Fact,
};

fn session(number: u8, id: &str, facts: &[(u64, FactKind)]) -> Session {
    let uid = TerminalUid([number; 16]);
    let facts = facts.iter().map(|(at, kind)| Fact {
        place: Place {
            uid,
            at: Moment(*at),
            seq: 0,
        },
        kind: kind.clone(),
    });
    Session {
        uid,
        record: Record {
            origin: Origin::ClaudeRecord,
            labels: [("thread".to_owned(), id.to_owned())].into(),
            ..Record::default()
        },
        facts: facts.collect(),
    }
}

fn said(text: &str) -> FactKind {
    FactKind::Said {
        text: text.to_owned(),
    }
}

fn line(at: u64, text: &str) -> Line {
    Line {
        place: Place {
            uid: TerminalUid([9; 16]),
            at: Moment(at),
            seq: 1,
        },
        until: Moment(at),
        text: text.to_owned(),
        joins_next: false,
    }
}

const ID: &str = "4d5e0afe-e0a1-4b70-86e6-b43c86def963";

/// How many sentences of the one session were heard, and whether its id was.
fn heard(facts: &[(u64, FactKind)], lines: &[Line]) -> (usize, bool) {
    let sessions = [session(1, ID, facts)];
    let sentences = Sentences::of(&sessions);
    let mut heard = Heard::default();
    lines
        .iter()
        .for_each(|line| sentences.hear(line, &mut heard));
    (
        heard.shown.get(&0).map_or(0, Vec::len),
        heard.ids.contains(&0),
    )
}

#[test]
fn a_sentence_is_known_by_its_letters_and_its_time() {
    let facts = [(
        1_000_000,
        said("**Both bugs** are fixed, see `sync.py`.\n\n- Naming"),
    )];
    // The screen leaves the signs out, breaks the row and puts its own in front.
    for row in [
        "● Both bugs are fixed, see sync.py.",
        "⏺ Both bugs are",
        "  Both bugs are fixed,   see sync.py. And more",
    ] {
        assert_eq!(heard(&facts, &[line(1_060_000, row)]), (1, false), "{row}");
    }
    for (at, row) in [
        // The same words an hour later are another showing of them.
        (1_000_000 + 3_600_000, "● Both bugs are fixed, see sync.py."),
        (1_000_000, "● Both bags are fixed, see sync.py."),
        (1_000_000, "● Both"),
    ] {
        assert_eq!(heard(&facts, &[line(at, row)]), (0, false), "{row}");
    }
    // Twice is once.
    let row = line(1_000_000, "● Both bugs are fixed, see sync.py.");
    assert_eq!(heard(&facts, &[row.clone(), row]), (1, false));
}

#[test]
fn a_session_shows_its_id_when_it_is_left() {
    let facts = [(1, said("短い文でも、文字が八つあれば足ります。"))];
    let rows = [
        line(9, &format!("claude --resume {ID}")),
        line(5, "● 短い文でも、文字が八つあれば足ります。"),
    ];
    assert_eq!(heard(&facts, &rows), (1, true));
    let other = line(9, "claude --resume 00000000-e0a1-4b70-86e6-b43c86def963");
    assert_eq!(heard(&facts, &[other]), (0, false));
}

#[test]
fn what_is_too_short_or_too_much_is_not_looked_for() {
    assert_eq!(start("1234567"), None);
    assert_eq!(start("123456789").as_deref(), Some("12345678"));
    let many: Vec<(u64, FactKind)> = (0..3_000)
        .map(|at| (at, said(&format!("{at} is the number of this one"))))
        .collect();
    let sessions = [session(1, ID, &many)];
    assert_eq!(Sentences::of(&sessions).all[0].len(), MAX_SENTENCES);
}

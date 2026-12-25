use super::*;
use crate::store::{
    Plain,
    support::{ok, uid},
};
use std::fs;
use yebisu_recall::model::GapCause;

fn started(at: u64) -> Line {
    let version = "1".to_owned();
    line(at, Fact::Started { version })
}

fn line(at: u64, fact: Fact) -> Line {
    Line {
        at: Moment(at),
        fact,
    }
}

fn alive(at: u64) -> Line {
    let whole = Moment(at - 2);
    line(at, Fact::Alive { whole })
}

fn outage(from: u64, to: u64, slept: bool) -> Outage {
    Outage {
        from: Moment(from),
        to: Moment(to),
        slept,
    }
}

#[test]
fn every_time_without_a_recorder_is_found() {
    let lines = [
        started(100),
        alive(130),
        alive(160),
        line(170, Fact::Stopped { whole: Moment(169) }),
        started(200),
        // Killed at some time after this.
        alive(230),
        started(300),
        // Killed before it could say anything.
        started(310),
        line(
            400,
            Fact::Slept {
                from: Moment(320),
                to: Moment(400),
            },
        ),
        alive(430),
    ];
    assert_eq!(
        outages(&lines),
        [
            outage(169, 200, false),
            outage(228, 300, false),
            outage(228, 310, false),
            outage(320, 400, true),
        ]
    );
    assert_eq!(whole_until(&lines), Moment(428));
    assert_eq!(whole_until(&lines[..4]), Moment(169));
    assert_eq!(whole_until(&[]), Moment(0));
}

#[test]
fn half_a_line_is_cut_off_and_the_next_one_is_whole() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("journal");
    let (mut journal, lines) = ok(Journal::open(path.clone(), Arc::new(Plain)));
    assert_eq!(lines, []);
    assert!(journal.add(Moment(1), Fact::Forgotten { uid: uid(1) }));
    assert!(journal.add(Moment(2), Fact::Storage { works: false }));
    drop(journal);
    let whole = ok(fs::read(&path));
    for len in 0..whole.len() {
        ok(fs::write(&path, &whole[..len]));
        let (mut journal, lines) = ok(Journal::open(path.clone(), Arc::new(Plain)));
        let count = whole[..len].iter().filter(|byte| **byte == b'\n').count();
        assert_eq!(lines.len(), count);
        journal.add(Moment(3), Fact::Paused { uid: uid(2) });
        assert_eq!(ok(read(&path)).len(), count + 1, "at {len}");
    }
}

#[test]
fn lines_of_a_newer_version_are_passed_over() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("journal");
    let text = "{\"at\":1,\"fact\":{\"flew\":{\"to\":\"the moon\"}}}\n{\"at\":2,\"fact\":{\"storage\":{\"works\":true}}}\n";
    ok(fs::write(&path, text));
    let lines = ok(read(&path));
    assert_eq!(lines, [line(2, Fact::Storage { works: true })]);
}

#[test]
fn a_year_of_signs_of_life_stays_small() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("journal");
    let mut text = Vec::new();
    for at in 0..10_000 {
        ok(serde_json::to_writer(&mut text, &alive(100 + at)));
        text.push(b'\n');
        if at == 5_000 {
            ok(serde_json::to_writer(&mut text, &started(100 + at)));
            text.push(b'\n');
        }
    }
    ok(fs::write(&path, text));
    let before = outages(&ok(read(&path)));
    let (mut journal, _) = ok(Journal::open(path.clone(), Arc::new(Plain)));
    ok(journal.shorten());
    let lines = ok(read(&path));
    assert_eq!(lines.len(), 3);
    assert_eq!(outages(&lines), before);
    // It goes on in the new file.
    journal.add(Moment(20_000), Fact::Storage { works: true });
    assert_eq!(ok(read(&path)).len(), 4);
}

#[test]
fn what_ran_before_the_first_start_is_no_loss() {
    let gap = |cause| Gap {
        cause,
        from: Moment(1),
        to: Moment(2),
        lines: None,
    };
    let loss = |at, cause| {
        line(
            at,
            Fact::Loss {
                uid: uid(1),
                gap: gap(cause),
            },
        )
    };
    let lines = [
        loss(5, GapCause::LinkLost),
        loss(15, GapCause::BeforeRecording),
        loss(16, GapCause::FellBehind),
    ];
    let found: Vec<_> = losses(&lines, Moment(10)).collect();
    assert_eq!(found, [(Moment(16), uid(1), gap(GapCause::FellBehind))]);
}

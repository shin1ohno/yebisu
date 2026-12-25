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

fn loss(at: u64, of: u8) -> Line {
    let gap = Gap {
        cause: GapCause::LinkLost,
        from: Moment(at),
        to: Moment(at),
        lines: None,
    };
    line(at, Fact::Loss { uid: uid(of), gap })
}

fn write(path: &Path, lines: impl IntoIterator<Item = Line>) {
    let mut text = Vec::new();
    for line in lines {
        ok(serde_json::to_writer(&mut text, &line));
        text.push(b'\n');
    }
    ok(fs::write(path, text));
}

/// A hostile program can make losses all day. The recorder still starts, and
/// knows what it must never forget.
#[test]
fn a_journal_with_too_many_lines_is_read_and_made_short() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("journal");
    let many = MAX_LINES as u64 * 5 / 2;
    let first = [started(1), line(2, Fact::Forgotten { uid: uid(1) })];
    let last = [alive(9_999_998), alive(9_999_999)];
    write(
        &path,
        first
            .into_iter()
            .chain((0..many).map(|at| loss(10 + at, 2)))
            .chain(last),
    );
    let long = ok(fs::metadata(&path)).len();
    let (mut journal, lines) = ok(Journal::open(path.clone(), Arc::new(Plain)));
    // The oldest losses went, and it says so.
    assert_eq!(lines.len(), MAX_LINES + 4);
    let omitted = many - MAX_LINES as u64;
    assert_eq!(lines[0].fact, Fact::Omitted { lines: omitted });
    assert!(forgotten(&lines).contains(&uid(1)));
    assert_eq!(whole_until(&lines), Moment(9_999_997));
    assert_eq!(lines[lines.len() - 2], loss(10 + many - 1, 2));
    let short = ok(fs::metadata(&path)).len();
    assert!(short < long / 2, "{short} of {long}");
    // It goes on, and says the same.
    assert!(journal.add(Moment(10_000_000), Fact::Storage { works: true }));
    let again = ok(read(&path));
    assert_eq!(again.len(), lines.len());
    assert_eq!(again[0].fact, Fact::Omitted { lines: omitted + 1 });
}

/// A host that is started every day never writes many signs of life in one run.
#[test]
fn signs_of_life_of_earlier_runs_are_counted() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("journal");
    let day = |day: u64| {
        let from = day * 10_000;
        let beats = (1..2_000).map(move |beat| alive(from + beat));
        [started(from + 1)].into_iter().chain(beats)
    };
    write(&path, (1..=5).flat_map(day));
    let before = outages(&ok(read(&path)));
    assert_eq!(before.len(), 4);
    let (_, lines) = ok(Journal::open(path.clone(), Arc::new(Plain)));
    assert_eq!(lines.len(), 10);
    assert_eq!(ok(fs::read_to_string(&path)).lines().count(), 10);
    assert_eq!(outages(&ok(read(&path))), before);
}

/// Started every three seconds, and killed before it can say anything.
#[test]
fn starts_that_led_to_nothing_are_two_lines() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("journal");
    write(&path, [alive(10)].into_iter().chain((20..900).map(started)));
    let lines = ok(read(&path));
    assert_eq!(lines, [alive(10), started(20), started(899)]);
    assert_eq!(
        outages(&lines),
        [outage(8, 20, false), outage(8, 899, false)]
    );
}

#[test]
fn a_line_without_an_end_takes_no_memory() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("journal");
    write(&path, [started(1)]);
    let mut text = ok(fs::read(&path));
    text.extend(vec![b'x'; 3 * MAX_LINE as usize + 5]);
    text.push(b'\n');
    text.extend_from_slice(b"{\"at\":2,\"fact\":{\"storage\":{\"works\":true}}}\n");
    text.extend(vec![b'y'; 2 * MAX_LINE as usize]);
    ok(fs::write(&path, &text));
    let wanted = [started(1), line(2, Fact::Storage { works: true })];
    assert_eq!(ok(read(&path)), wanted);
    let (mut journal, _) = ok(Journal::open(path.clone(), Arc::new(Plain)));
    journal.add(Moment(3), Fact::Storage { works: false });
    assert_eq!(ok(read(&path)).len(), 3);
}

/// Between two runs the clock was set right. How long nothing ran cannot be told
/// from it then.
#[test]
fn a_clock_that_was_set_back_makes_no_outage() {
    let lines = [
        started(5_000),
        alive(9_000),
        started(100),
        alive(200),
        started(300),
    ];
    assert_eq!(outages(&lines), [outage(198, 300, false)]);
}

#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The host record on disk: numbers without a hole, errors that are heard, and
//! what survives a crash.

mod origin_support;

use origin_support::{FakeClock, HOST, Temp, WALL, events, lines, soon};
use std::{
    fs::{self, OpenOptions},
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::Arc,
};
use yebisu_bell::{
    Error, random,
    record::{self, Damage, Decided, Fault, Item, RecordHandle, Recovered},
};
use yebisu_bell_core::{
    desk::{Closed, Outcome},
    id::{DeviceId, Digest, Epoch, HostId, QuestionId, RequestId},
    record::{EndedBy, Event, Handed},
    trust::Level,
};

/// The first moment of January 2027.
const NEXT_YEAR: u64 = 1_798_761_600_000;

fn open(temp: &Temp, clock: &Arc<FakeClock>, run: u8) -> (RecordHandle, Recovered) {
    let epoch = Epoch::from_bytes([run; 16]);
    record::open(&temp.state(), clock.clone(), epoch).unwrap()
}

/// The writer's thread ends when its handle is gone; only then is the lock free.
fn reopen(temp: &Temp, clock: &Arc<FakeClock>, run: u8) -> (RecordHandle, Recovered) {
    for _ in 0..1_000 {
        let epoch = Epoch::from_bytes([run; 16]);
        match record::open(&temp.state(), clock.clone(), epoch) {
            Ok(opened) => return opened,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
    panic!("the record stays locked");
}

fn file(temp: &Temp, name: &str) -> PathBuf {
    temp.path().join("record").join(name)
}

fn gap(number: u32) -> Event {
    Event::Gap {
        source: number.to_string(),
    }
}

fn question(seed: u8) -> QuestionId {
    QuestionId::from_bytes([seed; 16])
}

fn wait(seed: u8) -> Event {
    Event::Wait {
        question: question(seed),
        host: HOST,
        agent: "claude".to_owned(),
        source: "claude_hook".to_owned(),
        kind: "approval".to_owned(),
        answerable: true,
        seen_ms: WALL,
        expires_ms: WALL + 1,
        held_ms: 0,
    }
}

const DEVICE: DeviceId = DeviceId::from_bytes([1; 16]);

fn request(seed: u8) -> RequestId {
    RequestId::from_bytes([seed; 16])
}

fn content(seed: u8) -> String {
    Digest::from_bytes([seed; 32]).to_string()
}

fn committed(seed: u8) -> Event {
    Event::Committed {
        question: question(seed),
        device: DEVICE,
        request: request(seed),
        content: content(seed),
    }
}

fn handed(seed: u8, result: Handed) -> Event {
    Event::HandedOver {
        question: question(seed),
        request: request(seed),
        result,
    }
}

fn decided(seed: u8, outcome: Outcome) -> Event {
    Event::AnswerDecided {
        question: question(seed),
        device: DEVICE,
        request: request(seed),
        content: content(seed),
        outcome,
    }
}

fn resolved(seed: u8, by: EndedBy, reason: Closed) -> Event {
    Event::Resolved {
        question: question(seed),
        by,
        reason,
    }
}

#[tokio::test]
async fn every_append_is_on_disk_when_it_returns() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, recovered) = open(&temp, &clock, 1);
    assert!(recovered.closing.is_empty() && recovered.decided.is_empty());
    for number in 1..=5 {
        record.append(gap(number)).await.unwrap();
        let written = lines(&temp.state());
        let last = written.last().unwrap();
        assert_eq!(last.event, gap(number));
        assert_eq!(last.seq, u64::from(number));
        assert_eq!(last.at_ms, clock.now());
        assert_eq!(last.epoch, record.epoch());
        clock.advance(10);
    }
    assert!(!record.failing());
    let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(file(&temp, "2026-12.jsonl")), 0o600);
    assert_eq!(mode(temp.path().join("record")), 0o700);
}

#[tokio::test]
async fn callers_share_a_sync_and_each_keeps_its_order() {
    let temp = Temp::new();
    let (record, _) = open(&temp, &FakeClock::at(WALL), 1);
    let mut callers = tokio::task::JoinSet::new();
    for caller in 0..8_u32 {
        let record = record.clone();
        callers.spawn(async move {
            for step in 0..25 {
                let first = caller * 1_000 + step * 2;
                let both = vec![gap(first), gap(first + 1)];
                record.append_all(both).await.unwrap();
            }
        });
    }
    soon(callers.join_all()).await;
    let numbers: Vec<u32> = events(&temp.state())
        .into_iter()
        .map(|event| match event {
            Event::Gap { source } => source.parse().unwrap(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(numbers.len(), 400);
    for pair in numbers.chunks(2) {
        assert_eq!(pair[1], pair[0] + 1, "something came between two lines");
    }
    for caller in 0..8 {
        let own: Vec<u32> = numbers
            .iter()
            .copied()
            .filter(|number| number / 1_000 == caller)
            .collect();
        assert!(own.is_sorted() && own.len() == 50);
    }
}

#[tokio::test]
async fn numbers_go_on_after_a_restart() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    record.append_all(vec![gap(1), gap(2)]).await.unwrap();
    drop(record);
    let (record, _) = reopen(&temp, &clock, 2);
    record.append(gap(3)).await.unwrap();
    let written = lines(&temp.state());
    let seqs: Vec<u64> = written.iter().map(|line| line.seq).collect();
    assert_eq!(seqs, [1, 2, 3]);
    assert_ne!(written[1].epoch, written[2].epoch);
}

#[tokio::test]
async fn a_second_process_cannot_write_the_same_record() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    let second = record::open(&temp.state(), clock.clone(), random::epoch().unwrap());
    let error = second.err().unwrap().to_string();
    assert!(error.contains("another yebisu-bell"), "{error}");
    record.append(gap(1)).await.unwrap();
    // Reading needs no lock: `report` runs beside the service.
    assert_eq!(events(&temp.state()), [gap(1)]);
}

#[tokio::test]
async fn a_line_torn_by_a_crash_is_kept_and_reported() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    record.append_all(vec![gap(1), gap(2)]).await.unwrap();
    drop(record);
    let path = file(&temp, "2026-12.jsonl");
    let whole = fs::read(&path).unwrap();
    // The second line lost its end.
    fs::write(&path, &whole[..whole.len() - 7]).unwrap();
    let (record, _) = reopen(&temp, &clock, 2);
    record.append(gap(3)).await.unwrap();

    let items: Vec<Item> = record::read(&temp.state())
        .unwrap()
        .map(|item| item.unwrap())
        .collect();
    let seqs: Vec<Option<u64>> = items
        .iter()
        .map(|item| match item {
            Item::Line(line) => Some(line.seq),
            Item::Damaged(_) => None,
        })
        .collect();
    assert_eq!(seqs, [Some(1), None, Some(2), Some(3)]);
    let expected = Damage {
        file: "2026-12.jsonl".to_owned(),
        line: 2,
        fault: Fault::Unreadable,
    };
    assert_eq!(items[1], Item::Damaged(expected));
    let Item::Line(repair) = &items[2] else {
        panic!("{items:?}");
    };
    let source = "record".to_owned();
    assert_eq!(repair.event, Event::Gap { source });

    // Repaired once: the next start finds nothing to do.
    drop(record);
    let (record, _) = reopen(&temp, &clock, 3);
    record.append(gap(4)).await.unwrap();
    let count = record::read(&temp.state()).unwrap().count();
    assert_eq!(count, 5);
}

#[tokio::test]
async fn garbage_at_the_end_does_not_stop_the_record() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    record.append(gap(1)).await.unwrap();
    drop(record);
    // A file system after a power loss: a block of zeros, longer than any line.
    let mut damaged = OpenOptions::new()
        .append(true)
        .open(file(&temp, "2026-12.jsonl"))
        .unwrap();
    damaged.write_all(&vec![0; 100_000]).unwrap();
    let (record, _) = reopen(&temp, &clock, 2);
    record.append(gap(2)).await.unwrap();
    let mut seqs = Vec::new();
    let mut faults = Vec::new();
    for item in record::read(&temp.state()).unwrap() {
        match item.unwrap() {
            Item::Line(line) => seqs.push(line.seq),
            Item::Damaged(damage) => faults.push((damage.line, damage.fault)),
        }
    }
    assert_eq!(seqs, [1, 2, 3]);
    assert_eq!(faults, [(2, Fault::Unreadable)]);
}

#[tokio::test]
async fn every_month_has_a_file_and_the_order_survives_a_wrong_clock() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    record.append(gap(1)).await.unwrap();
    clock.set_wall(NEXT_YEAR);
    record.append(gap(2)).await.unwrap();
    // The clock is corrected backwards: the lines stay behind the newest ones.
    clock.set_wall(WALL);
    record.append(gap(3)).await.unwrap();
    drop(record);
    let (record, _) = reopen(&temp, &clock, 2);
    record.append(gap(4)).await.unwrap();
    let seqs: Vec<u64> = lines(&temp.state()).iter().map(|line| line.seq).collect();
    assert_eq!(seqs, [1, 2, 3, 4]);
    let count = |name| {
        fs::read_to_string(file(&temp, name))
            .unwrap()
            .lines()
            .count()
    };
    assert_eq!(count("2026-12.jsonl"), 1);
    assert_eq!(count("2027-01.jsonl"), 3);
}

/// A crash at the turn of a month can tear the old file and leave the new one
/// empty. Only the end of the newest file is where the next line goes.
#[tokio::test]
async fn an_empty_new_file_is_not_repaired_for_the_old_one() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    record.append(gap(1)).await.unwrap();
    drop(record);
    let old = file(&temp, "2026-12.jsonl");
    let whole = fs::read(&old).unwrap();
    fs::write(&old, &whole[..whole.len() - 7]).unwrap();
    let new = file(&temp, "2027-01.jsonl");
    fs::write(&new, "").unwrap();
    let clock = FakeClock::at(NEXT_YEAR);
    let (record, _) = reopen(&temp, &clock, 2);
    record.append(gap(2)).await.unwrap();
    let written = fs::read_to_string(&new).unwrap();
    assert_eq!(written.lines().count(), 2);
    assert!(written.lines().all(|line| !line.is_empty()));
    assert_eq!(fs::read(&old).unwrap().len(), whole.len() - 7);
}

#[tokio::test]
async fn a_failed_write_is_heard_and_leaves_no_trace() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    record.append(gap(1)).await.unwrap();
    // The next month's file cannot be opened.
    let blocked = file(&temp, "2027-01.jsonl");
    fs::create_dir(&blocked).unwrap();
    clock.set_wall(NEXT_YEAR);
    for _ in 0..3 {
        let error = record.append(gap(2)).await.unwrap_err();
        assert!(matches!(error, Error::File { .. }), "{error}");
        assert!(record.failing());
    }
    fs::remove_dir(&blocked).unwrap();
    record.append(gap(3)).await.unwrap();
    assert!(!record.failing());
    let written = lines(&temp.state());
    assert_eq!(written.len(), 2);
    assert_eq!((written[1].seq, &written[1].event), (2, &gap(3)));
}

#[tokio::test]
async fn a_line_that_is_too_long_harms_only_its_own_caller() {
    let temp = Temp::new();
    let (record, _) = open(&temp, &FakeClock::at(WALL), 1);
    let long = Event::Gap {
        source: "x".repeat(20_000),
    };
    let with_long = record.append_all(vec![gap(1), long, gap(2)]);
    let (refused, written) = tokio::join!(with_long, record.append(gap(3)));
    assert!(matches!(refused, Err(Error::Core(_))));
    written.unwrap();
    assert_eq!(events(&temp.state()), [gap(3)]);
}

#[tokio::test]
async fn a_damaged_line_hides_no_other_line() {
    let temp = Temp::new();
    let (record, _) = open(&temp, &FakeClock::at(WALL), 1);
    let many = (1..=6).map(gap).collect();
    record.append_all(many).await.unwrap();
    let path = file(&temp, "2026-12.jsonl");
    let text = fs::read_to_string(&path).unwrap();
    let mut rows: Vec<&str> = text.lines().collect();
    rows[1] = "{}";
    rows.remove(3);
    rows.push(rows[0]);
    fs::write(&path, rows.join("\n") + "\n").unwrap();
    // Files that are not part of the record do not count.
    fs::write(file(&temp, "notes.jsonl"), "x\n").unwrap();
    fs::write(file(&temp, "2026-1x.jsonl"), "x\n").unwrap();
    let found: Vec<Result<u64, Fault>> = record::read(&temp.state())
        .unwrap()
        .map(|item| match item.unwrap() {
            Item::Line(line) => Ok(line.seq),
            Item::Damaged(damage) => Err(damage.fault),
        })
        .collect();
    assert_eq!(
        found,
        [
            Ok(1),
            Err(Fault::Unreadable),
            // The unreadable line had a number, too.
            Err(Fault::Missing(1)),
            Ok(3),
            Err(Fault::Missing(1)),
            Ok(5),
            Ok(6),
            Err(Fault::Repeated),
            Ok(1),
        ]
    );
}

#[tokio::test]
async fn a_restart_ends_every_wait_with_what_is_known() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    let before = vec![
        wait(1), // open
        wait(2), // answered and finished
        committed(2),
        handed(2, Handed::Applied),
        decided(2, Outcome::Applied),
        resolved(2, EndedBy::Device, Closed::Answered),
        wait(3), // a crash right after the commit
        committed(3),
        wait(4), // a crash between the hand-over and its decision
        committed(4),
        handed(4, Handed::Applied),
        wait(5), // a crash before the last line
        committed(5),
        handed(5, Handed::Lost),
        decided(5, Outcome::Lost),
        wait(6), // refused a press and stayed open
        decided(6, Outcome::NeedsMoreTrust),
    ];
    record.append_all(before).await.unwrap();
    drop(record);
    let (_, recovered) = reopen(&temp, &clock, 2);
    let gone = |seed| resolved(seed, EndedBy::AgentGone, Closed::Withdrawn);
    assert_eq!(
        recovered.closing,
        [
            gone(1),
            handed(3, Handed::Unknown),
            decided(3, Outcome::Unknown),
            gone(3),
            decided(4, Outcome::Applied),
            resolved(4, EndedBy::Device, Closed::Answered),
            resolved(5, EndedBy::Terminal, Closed::AnsweredAtTerminal),
            gone(6),
        ]
    );
    let known: Vec<(u8, Outcome)> = recovered
        .decided
        .iter()
        .map(|decided: &Decided| (decided.content[0], decided.outcome))
        .collect();
    assert_eq!(
        known,
        [
            (2, Outcome::Applied),
            (5, Outcome::Lost),
            (6, Outcome::NeedsMoreTrust),
            (3, Outcome::Unknown),
            (4, Outcome::Applied),
        ]
    );
    assert!(recovered.decided.iter().all(|press| press.device == DEVICE));
}

#[tokio::test]
async fn recovery_reaches_over_a_new_month() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    record.append(wait(1)).await.unwrap();
    clock.set_wall(NEXT_YEAR);
    record.append(wait(2)).await.unwrap();
    drop(record);
    let (_, recovered) = reopen(&temp, &clock, 2);
    assert_eq!(recovered.closing.len(), 2);
}

#[tokio::test]
async fn a_damaged_hash_does_not_stop_the_next_start() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    let damaged = Event::Committed {
        question: question(1),
        device: DEVICE,
        request: request(1),
        content: "x".repeat(16_000),
    };
    record.append_all(vec![wait(1), damaged]).await.unwrap();
    drop(record);
    let (record, recovered) = reopen(&temp, &clock, 2);
    assert!(recovered.decided.is_empty());
    assert_eq!(recovered.closing.len(), 3);
    record.append_all(recovered.closing).await.unwrap();
    drop(record);
    let (_, recovered) = reopen(&temp, &clock, 3);
    assert!(recovered.closing.is_empty());
}

/// A hub's record has copies of its satellites' lines. The start of the hub does
/// not end their questions, however old the line is that says whose record it is.
#[tokio::test]
async fn a_hub_does_not_end_the_questions_of_its_satellites() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    let of = |host: HostId, seed| match wait(seed) {
        Event::Wait {
            question,
            agent,
            source,
            kind,
            answerable,
            seen_ms,
            expires_ms,
            held_ms,
            ..
        } => Event::Wait {
            question,
            host,
            agent,
            source,
            kind,
            answerable,
            seen_ms,
            expires_ms,
            held_ms,
        },
        other => other,
    };
    let (here, there) = (HostId::from_bytes([1; 32]), HostId::from_bytes([2; 32]));
    let start = Event::Start {
        host: here,
        version: "1".to_owned(),
    };
    record.append(start).await.unwrap();
    for month in 1..4 {
        clock.set_wall(WALL + month * 32 * 86_400_000);
        let seed = u8::try_from(month).unwrap();
        let lines = vec![
            of(there, seed),
            of(here, seed + 10),
            of(there, seed + 20),
            resolved(seed + 20, EndedBy::Device, Closed::Answered),
        ];
        record.append_all(lines).await.unwrap();
    }
    drop(record);
    let (_, recovered) = reopen(&temp, &clock, 2);
    let gone = |seed| resolved(seed, EndedBy::AgentGone, Closed::Withdrawn);
    assert_eq!(recovered.closing, [gone(12), gone(13)]);
    let copied: Vec<_> = recovered
        .copied
        .iter()
        .map(|copied| (copied.question, copied.host, copied.resolved))
        .collect();
    let expected = [(2, false), (22, true), (3, false), (23, true)];
    assert_eq!(
        copied,
        expected.map(|(seed, ended)| (question(seed), there, ended))
    );
    // Only its own lines would go to a hub of its own.
    assert_eq!(recovered.lines.len(), 2);
}

/// A hub that was killed cannot know whether a satellite got the press it had
/// just passed on, but it knows that there was one.
#[tokio::test]
async fn a_press_without_a_decision_is_remembered_as_such() {
    let temp = Temp::new();
    let clock = FakeClock::at(WALL);
    let (record, _) = open(&temp, &clock, 1);
    let received = |seed| Event::AnswerReceived {
        question: question(seed),
        device: DEVICE,
        request: request(seed),
        level: Level::Locked,
        surface: "notice".to_owned(),
        sent_ms: 0,
    };
    let lines = vec![
        received(1),
        received(2),
        decided(1, Outcome::HostUnreachable),
    ];
    record.append_all(lines).await.unwrap();
    drop(record);
    let (_, recovered) = reopen(&temp, &clock, 2);
    assert_eq!(recovered.undecided, [(DEVICE, request(2))]);
}

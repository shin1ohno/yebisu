#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review of the record: a crash can leave any number of bytes of the last
//! write, and the next run has to go on from there.

mod origin_support;

use origin_support::{FakeClock, HOST, Temp, WALL};
use std::{fs, path::PathBuf, sync::Arc};
use yebisu_bell::record::{self, Fault, Item, RecordHandle, Recovered};
use yebisu_bell_core::{
    id::{Epoch, QuestionId},
    record::Event,
};

fn open(temp: &Temp, clock: &Arc<FakeClock>, run: u8) -> (RecordHandle, Recovered) {
    for _ in 0..1_000 {
        let epoch = Epoch::from_bytes([run; 16]);
        match record::open(&temp.state(), clock.clone(), epoch) {
            Ok(opened) => return opened,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
    panic!("the record stays locked");
}

fn file(temp: &Temp) -> PathBuf {
    temp.path().join("record/2026-12.jsonl")
}

fn wait(seed: u8) -> Event {
    Event::Wait {
        question: QuestionId::from_bytes([seed; 16]),
        host: HOST,
        agent: "claude".to_owned(),
        source: "claude_hook".to_owned(),
        kind: "approval".to_owned(),
        answerable: true,
        seen_ms: WALL,
        expires_ms: WALL + 1,
    }
}

/// What one crash and the next start leave behind.
struct After {
    seqs: Vec<u64>,
    faults: Vec<Fault>,
    /// Waits in the record without an end, although an earlier run began them.
    unended: usize,
}

/// Writes one wait and then a second one, of which a crash leaves all but the
/// last `lost` bytes. The next run writes the lines that recovery asks for.
async fn crash(temp: &Temp, whole: &[u8], lost: usize) -> After {
    let _ = fs::remove_file(file(temp));
    fs::write(file(temp), &whole[..whole.len() - lost]).unwrap();
    let clock = FakeClock::at(WALL);
    let (record, recovered) = open(temp, &clock, 2);
    record.append_all(recovered.closing).await.unwrap();
    record.append(Event::Stop {}).await.unwrap();
    drop(record);
    let mut after = After {
        seqs: Vec::new(),
        faults: Vec::new(),
        unended: 0,
    };
    let mut open = Vec::new();
    for item in record::read(&temp.state()).unwrap() {
        match item.unwrap() {
            Item::Line(line) => {
                after.seqs.push(line.seq);
                match line.event {
                    Event::Wait { question, .. } => open.push(question),
                    Event::Resolved { question, .. } => open.retain(|one| *one != question),
                    _ => {}
                }
            }
            Item::Damaged(damage) => after.faults.push(damage.fault),
        }
    }
    after.unended = open.len();
    after
}

async fn two_waits(temp: &Temp) -> (Vec<u8>, usize) {
    let (record, _) = open(temp, &FakeClock::at(WALL), 1);
    record.append(wait(1)).await.unwrap();
    let first = fs::metadata(file(temp)).unwrap().len();
    record.append(wait(2)).await.unwrap();
    drop(record);
    let whole = fs::read(file(temp)).unwrap();
    let second = whole.len() - usize::try_from(first).unwrap();
    (whole, second)
}

/// The rest of a write may lack nothing but its line feed. The next run counts
/// that line as torn, uses its number again, and then ends it with a line feed,
/// which makes it a whole line: two lines have one number, and a wait of the
/// run before never ends.
#[tokio::test]
#[ignore = "finding: a last line that lacks only its line feed becomes valid beside a second line of its number"]
async fn a_line_that_lacks_only_its_line_feed_is_not_counted_twice() {
    let temp = Temp::new();
    let (whole, _) = two_waits(&temp).await;
    let after = crash(&temp, &whole, 1).await;
    let mut once = after.seqs.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(
        after.seqs, once,
        "a number was used twice: {:?}",
        after.faults
    );
    assert_eq!(after.unended, 0, "a wait of the run before never ends");
}

/// Worth keeping: every other cut of the last line costs that line alone.
#[tokio::test]
async fn any_other_cut_costs_only_the_last_line() {
    let temp = Temp::new();
    let (whole, second) = two_waits(&temp).await;
    for lost in std::iter::once(0).chain(2..=second) {
        let after = crash(&temp, &whole, lost).await;
        assert!(after.seqs.is_sorted(), "{lost}: {:?}", after.seqs);
        let count = u64::try_from(after.seqs.len()).unwrap();
        assert_eq!(after.seqs, (1..=count).collect::<Vec<_>>(), "{lost}");
        assert_eq!(after.unended, 0, "{lost}");
        let torn = lost != 0 && lost != second;
        let expected = if torn {
            vec![Fault::Unreadable]
        } else {
            Vec::new()
        };
        assert_eq!(after.faults, expected, "{lost}");
    }
}

use super::*;
use crate::{
    clock::Clock,
    hub::{HubRecord, Written},
};
use std::sync::{
    Mutex as Lines, PoisonError,
    atomic::{AtomicUsize, Ordering},
};
use yebisu_bell_core::{
    desk::Closed,
    id::RequestId,
    record::{EndedBy, Proof},
};

const HOST: HostId = HostId::from_bytes([8; 32]);
const NOW: u64 = 1_800_000_000_000;

struct Now;

impl Clock for Now {
    fn wall_ms(&self) -> u64 {
        NOW
    }

    fn mono_ms(&self) -> u64 {
        0
    }
}

/// A disk that fails a few times first.
#[derive(Default)]
struct Disk {
    lines: Lines<Vec<Event>>,
    failures: AtomicUsize,
}

impl HubRecord for Disk {
    fn write(&self, events: Vec<Event>) -> Written<'_> {
        Box::pin(async move {
            let failing = self.failures.load(Ordering::SeqCst);
            if failing > 0 {
                self.failures.store(failing - 1, Ordering::SeqCst);
                return Err(Error::Stopped("the record"));
            }
            let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
            lines.extend(events);
            Ok(())
        })
    }
}

fn question(seed: u8) -> QuestionId {
    QuestionId::from_bytes([seed; 16])
}

/// A wait that began 100 ms before its line, on a clock of its own.
fn wait(seed: u8, at_ms: u64, ago_ms: u64) -> Copied {
    Copied {
        seq: 1,
        at_ms,
        ago_ms,
        event: Event::Wait {
            question: question(seed),
            host: HOST,
            agent: "claude\n\u{202e}".to_owned(),
            source: "claude_hook".to_owned(),
            kind: "approval".to_owned(),
            answerable: true,
            seen_ms: at_ms - 100,
            expires_ms: at_ms + 60_000,
            held_ms: 20_000,
        },
    }
}

fn after(event: Event) -> Copied {
    Copied {
        seq: 2,
        at_ms: 0,
        ago_ms: 0,
        event,
    }
}

fn resolved(seed: u8) -> Copied {
    after(Event::Resolved {
        question: question(seed),
        by: EndedBy::Device,
        reason: Closed::Answered,
    })
}

fn resumed(seed: u8) -> Copied {
    after(Event::Resumed {
        question: question(seed),
        seen_ms: 0,
    })
}

fn proved(seed: u8) -> Copied {
    after(Event::Proved {
        question: question(seed),
        request: RequestId::from_bytes([3; 16]),
        result: Proof::Applied,
    })
}

fn notes(disk: &Arc<Disk>, copied: Vec<record::Copied>) -> Notes {
    Notes::new(disk.clone(), Arc::new(Now), copied)
}

/// A satellite that thinks it is 1970, or next year, and was not connected for
/// an hour: the hub's record has the times of the hub.
#[tokio::test]
async fn times_are_those_of_the_hub() {
    let disk = Arc::new(Disk::default());
    let notes = notes(&disk, Vec::new());
    for (seed, theirs) in [(1, 5_000), (2, NOW + 31_536_000_000)] {
        let mut went_on = resumed(seed);
        (went_on.at_ms, went_on.ago_ms) = (theirs + 900, 3_600_000);
        went_on.event = Event::Resumed {
            question: question(seed),
            seen_ms: theirs + 200,
        };
        let lines = vec![wait(seed, theirs, 3_600_000), went_on];
        assert!(notes.take(HOST, lines).await.unwrap());
    }
    for line in disk.lines.lock().unwrap().iter() {
        if let Event::Resumed { seen_ms, .. } = line {
            assert_eq!(*seen_ms, NOW - 3_600_000 - 700);
            continue;
        }
        let Event::Wait {
            agent,
            seen_ms,
            expires_ms,
            held_ms,
            ..
        } = line
        else {
            panic!("{line:?}");
        };
        assert_eq!(*seen_ms, NOW - 3_600_000 - 100);
        assert_eq!(*expires_ms, NOW - 3_600_000 + 60_000);
        assert_eq!(
            (*held_ms, agent.contains(['\n', '\u{202e}'])),
            (20_000, false)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn every_line_is_written_once_whatever_the_disk_or_the_link_do() {
    let disk = Arc::new(Disk::default());
    disk.failures.store(3, Ordering::SeqCst);
    let first = notes(&disk, Vec::new());
    let batch = || {
        let lines = [wait(1, 5_000, 0), resolved(1), resumed(1), proved(1)];
        lines.into_iter().chain([resolved(1), proved(1)]).collect()
    };
    // The link broke before the satellite heard that they were written.
    let (one, two) = tokio::join!(first.take(HOST, batch()), first.take(HOST, batch()));
    one.unwrap();
    two.unwrap();
    assert_eq!(disk.lines.lock().unwrap().len(), 4);
    // The hub was restarted, and its record says what it has.
    let known = record::Copied {
        question: question(1),
        host: HOST,
        resolved: true,
        resumed: false,
        proved: false,
    };
    let second = notes(&disk, vec![known]);
    second.take(HOST, batch()).await.unwrap();
    let lines = disk.lines.lock().unwrap().clone();
    assert_eq!(lines.len(), 6);
    assert!(matches!(lines[4], Event::Resumed { .. }));
    assert!(matches!(lines[5], Event::Proved { .. }));
}

#[tokio::test]
async fn another_host_and_other_lines_are_left_out() {
    let disk = Arc::new(Disk::default());
    let notes = notes(&disk, Vec::new());
    let other = HostId::from_bytes([9; 32]);
    notes.take(other, vec![wait(1, 5_000, 0)]).await.unwrap();
    notes.take(HOST, vec![wait(1, 5_000, 0)]).await.unwrap();
    let mut foreign = vec![resolved(1), resumed(1), proved(1)];
    foreign.extend([resolved(2), proved(2), after(Event::Stop {})]);
    notes.take(other, foreign).await.unwrap();
    assert_eq!(disk.lines.lock().unwrap().len(), 1);
}

/// A satellite that repeats itself, or was taken over, cannot fill the disk.
#[tokio::test]
async fn a_host_has_only_so_many_questions_written_down() {
    let disk = Arc::new(Disk::default());
    let notes = notes(&disk, Vec::new());
    let numbered = |number: u32| {
        let mut line = wait(1, 5_000, 0);
        let Event::Wait { question, .. } = &mut line.event else {
            panic!("{line:?}");
        };
        let mut id = [0; 16];
        id[..4].copy_from_slice(&number.to_be_bytes());
        *question = QuestionId::from_bytes(id);
        line
    };
    let mut number = 0;
    loop {
        let batch = (number..number + 64).map(numbered).collect();
        number += 64;
        if !notes.take(HOST, batch).await.unwrap() {
            break;
        }
    }
    let written = usize::try_from(WRITTEN.at_once).unwrap();
    assert_eq!(disk.lines.lock().unwrap().len(), written);
    // What belongs to a question that is there is still taken, and so are the
    // questions of another host.
    let mut end = resolved(1);
    end.event = Event::Resolved {
        question: question_of(&numbered(0)),
        by: EndedBy::Device,
        reason: Closed::Answered,
    };
    assert!(notes.take(HOST, vec![end]).await.unwrap());
    let mut other = numbered(number + 1);
    let there = HostId::from_bytes([9; 32]);
    if let Event::Wait { host, .. } = &mut other.event {
        *host = there;
    }
    assert!(notes.take(there, vec![other]).await.unwrap());
    assert_eq!(disk.lines.lock().unwrap().len(), written + 2);
}

fn question_of(line: &Copied) -> QuestionId {
    record::recover::question_of(&line.event).unwrap()
}

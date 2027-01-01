use super::{Answer, Ask, Output, Owner, Reader, Run};
use crate::host_files::{Error, HostPath, preview::Preview, script::START};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn owner(generation: u64) -> Owner {
    Owner {
        host: "dev".into(),
        generation,
    }
}

fn file(path: &str) -> Ask {
    Ask::File(HostPath::resolve(path, None).unwrap_or_else(|e| panic!("{e:?}")))
}

fn printed(text: &str) -> Output {
    Output {
        code: Some(0),
        bytes: [START, text.as_bytes()].concat(),
    }
}

fn wait(reader: &mut Reader, now: &Owner) -> Result<Answer, Error> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(answer) = reader.take(now) {
            return answer;
        }
        assert!(Instant::now() < deadline, "no answer");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Runs until cancelled when the script names `/slow`.
fn slow(cancelled_runs: Arc<AtomicUsize>, scripts: Arc<Mutex<Vec<String>>>) -> Run {
    Arc::new(move |_, script, _, cancelled| {
        scripts
            .lock()
            .unwrap_or_else(|e| panic!("{e}"))
            .push(script.to_owned());
        if !script.contains("'/slow") {
            return Ok(printed("fast"));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cancelled() {
            assert!(Instant::now() < deadline, "never cancelled");
            std::thread::sleep(Duration::from_millis(1));
        }
        cancelled_runs.fetch_add(1, Ordering::SeqCst);
        Err(Error::Cancelled)
    })
}

#[test]
fn a_new_question_stops_the_one_that_runs_and_only_it_is_answered() {
    let (stopped, scripts) = (Arc::default(), Arc::default());
    let run = slow(Arc::clone(&stopped), Arc::clone(&scripts));
    let mut reader = Reader::start(owner(1), run).unwrap_or_else(|| panic!("thread"));
    reader.ask(file("/slow"));
    while scripts.lock().is_ok_and(|scripts| scripts.is_empty()) {
        std::thread::sleep(Duration::from_millis(1));
    }
    reader.ask(file("/fast"));
    let Ok(Answer::File(Preview::Text(source))) = wait(&mut reader, &owner(1)) else {
        panic!("no file")
    };
    assert_eq!(source.lines, ["fast"]);
    assert_eq!(stopped.load(Ordering::SeqCst), 1);
    assert!(!reader.waiting());
    assert!(reader.take(&owner(1)).is_none(), "answered twice");
}

#[test]
fn an_answer_for_an_older_connection_is_refused() {
    let run: Run = Arc::new(|_, _, _, _| Ok(printed("old")));
    let mut reader = Reader::start(owner(1), run).unwrap_or_else(|| panic!("thread"));
    reader.ask(file("/a"));
    std::thread::sleep(Duration::from_millis(50));
    assert!(matches!(reader.take(&owner(2)), Some(Err(Error::Changed))));
    assert!(reader.take(&owner(1)).is_none(), "the old answer came back");
}

#[test]
fn closing_the_sheet_stops_the_command() {
    let stopped = Arc::default();
    let scripts: Arc<Mutex<Vec<String>>> = Arc::default();
    let run = slow(Arc::clone(&stopped), Arc::clone(&scripts));
    let mut reader = Reader::start(owner(1), run).unwrap_or_else(|| panic!("thread"));
    reader.ask(file("/slow"));
    while scripts.lock().is_ok_and(|scripts| scripts.is_empty()) {
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(reader);
    let deadline = Instant::now() + Duration::from_secs(5);
    while stopped.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "the command ran on");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn more_than_the_limit_is_refused() {
    let run: Run = Arc::new(|_, _, _, _| {
        Ok(Output {
            code: Some(0),
            bytes: [START, &vec![0; crate::host_files::MAX_FILE + 1]].concat(),
        })
    });
    let mut reader = Reader::start(owner(1), run).unwrap_or_else(|| panic!("thread"));
    reader.ask(file("/a"));
    assert!(matches!(wait(&mut reader, &owner(1)), Err(Error::TooLarge)));
}

/// An answer that was ready when the next question came is not its answer.
#[test]
fn an_answer_to_the_question_before_is_dropped() {
    let stop = Arc::new(AtomicUsize::new(0));
    let seen = stop.clone();
    let run: Run = Arc::new(move |_, script, _, cancelled| {
        while script.contains("second") && !cancelled() && seen.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(printed("text"))
    });
    let mut reader = Reader::start(owner(1), run).unwrap_or_else(|| panic!("thread"));
    reader.ask(file("/first"));
    let ready = |reader: &Reader| reader.answer.lock().is_ok_and(|slot| slot.is_some());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready(&reader) {
        assert!(Instant::now() < deadline, "no answer");
        std::thread::sleep(Duration::from_millis(1));
    }
    reader.ask(file("/second"));
    assert!(reader.take(&owner(1)).is_none(), "the first file's text");
    stop.store(1, Ordering::SeqCst);
    assert!(wait(&mut reader, &owner(1)).is_ok());
}

/// A command takes a while to end. However often a person goes back and taps
/// again meanwhile, the last tap is answered.
#[test]
fn the_newest_question_is_answered_however_many_came_before() {
    let ends = Arc::new(AtomicUsize::new(0));
    let ended = ends.clone();
    let run: Run = Arc::new(move |_, script, _, _| {
        while script.contains("'/slow") && ended.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(printed(if script.contains("'/last") {
            "last"
        } else {
            "other"
        }))
    });
    let mut reader = Reader::start(owner(1), run).unwrap_or_else(|| panic!("thread"));
    reader.ask(file("/slow"));
    std::thread::sleep(Duration::from_millis(30));
    for _ in 0..20 {
        reader.cancel();
        reader.ask(file("/more"));
    }
    reader.ask(file("/last"));
    ends.store(1, Ordering::SeqCst);
    let Ok(Answer::File(Preview::Text(source))) = wait(&mut reader, &owner(1)) else {
        panic!("no file")
    };
    assert_eq!(source.lines, ["last"]);
}

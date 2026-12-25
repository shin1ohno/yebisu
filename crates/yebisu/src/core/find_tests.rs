use super::*;
use crate::core_mock::Host;
use std::sync::Arc;

fn ask(answers: &Arc<Answers>, id: &str, query: &str) -> Ask {
    Ask {
        id: id.into(),
        pane: "t1".into(),
        query: query.into(),
        direction: SearchDirection::Backward,
        previous: None,
        above_end: 0,
        rows: 300,
        size: Size::new(80, 24).unwrap_or_else(|e| panic!("{e}")),
        answers: Arc::downgrade(answers),
    }
}

fn answer(answers: &Answers) -> (String, Result<Found, State>) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(answer) = answers.take() {
            return answer;
        }
        assert!(Instant::now() < until, "no answer");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A closed find bar leaves no second view of the terminal behind, and the
/// next bar gets its own.
#[test]
fn issue_89_the_reader_ends_with_its_find_bar() {
    let host = Host::default();
    host.history().enable(100_000);
    host.history().print("t1", 300);
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    let mut finder = Finder::default();
    let bar = Arc::new(Answers::default());
    finder.ask(&backend, ask(&bar, "1", "99"));
    let (id, found) = answer(&bar);
    assert_eq!((id.as_str(), found.map(|f| f.total)), ("1", Ok(3)));
    drop(bar);
    let gone = Arc::new(Answers::default());
    let until = Instant::now() + Duration::from_secs(10);
    let (_, queue) = finder.reader.clone().unwrap_or_else(|| panic!("reader"));
    let dead = || Ask {
        answers: Weak::new(),
        ..ask(&gone, "2", "99")
    };
    while !matches!(queue.try_send(dead()), Err(TrySendError::Disconnected(_))) {
        assert!(Instant::now() < until, "the reader goes on");
        std::thread::sleep(Duration::from_millis(50));
    }
    finder.ask(&backend, ask(&gone, "3", "199"));
    let (id, found) = answer(&gone);
    assert_eq!((id.as_str(), found.map(|f| f.total)), ("3", Ok(1)));
    let attaches = host.history().attaches("t1");
    assert_eq!(attaches.len(), 2, "{attaches:?}");
    assert!(attaches.iter().all(|a| a.observe && a.history == 10_000));
}

/// A terminal that is gone answers at once instead of leaving the bar waiting.
#[test]
fn issue_89_a_terminal_that_cannot_be_read_says_so() {
    let (backend, _wire) = Host::default()
        .recorded(false)
        .unwrap_or_else(|e| panic!("{e}"));
    backend.core().disconnect();
    let bar = Arc::new(Answers::default());
    Finder::default().ask(&backend, ask(&bar, "1", "99"));
    assert_eq!(answer(&bar), ("1".into(), Err(State::SendFailed)));
}

/// A long history arrives in pieces; the first answer waits for all of it.
#[test]
fn issue_89_the_first_answer_counts_the_whole_history() {
    let host = Host::default();
    host.history().enable(100_000);
    host.history().print("t1", 9_000);
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    let bar = Arc::new(Answers::default());
    let all = Ask {
        rows: 9_000,
        ..ask(&bar, "1", "t1:")
    };
    Finder::default().ask(&backend, all);
    let (_, found) = answer(&bar);
    assert_eq!(found.map(|f| (f.total, f.rows)), Ok((9_000, 9_000)));
}

/// Over a slow link the pieces of one history are apart: none is counted
/// alone, and a history that never comes does not wait for ever.
#[test]
fn issue_89_a_part_of_the_history_is_no_answer() {
    let short = Duration::from_millis(50);
    assert!(!arrived(24, 9_000, None, short), "nothing came yet");
    assert!(!arrived(400, 9_000, Some(short), short), "more is coming");
    assert!(arrived(9_000, 9_000, Some(short), short));
    assert!(arrived(400, 9_000, Some(QUIET), QUIET), "that is all of it");
    assert!(arrived(24, 9_000, None, FIRST_READ));
}

/// More rows than are asked for: the count waits for the last of them.
#[test]
fn issue_89_the_first_answer_has_the_newest_rows_over_a_slow_link() {
    let host = Host::default();
    host.history().enable(100_000);
    host.history().print("t1", 12_000);
    host.history().pace(Duration::from_millis(50));
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    let bar = Arc::new(Answers::default());
    let all = Ask {
        rows: 12_000,
        ..ask(&bar, "1", "t1:")
    };
    Finder::default().ask(&backend, all);
    let found = answer(&bar).1.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!((found.total, found.line.as_str()), (10_024, "t1:0011999"));
}

/// The drawn view gets new output first. A search asked for from what it shows
/// waits for the same rows here, but not for rows that never come.
#[test]
fn issue_89_a_search_sees_the_rows_the_drawn_view_already_has() {
    let host = Host::default();
    host.history().enable(100_000);
    host.history().print("t1", 300);
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    let mut finder = Finder::default();
    let bar = Arc::new(Answers::default());
    finder.ask(&backend, ask(&bar, "1", "99"));
    assert_eq!(answer(&bar).1.map(|f| f.total), Ok(3));
    let more = |id| Ask {
        rows: 400,
        ..ask(&bar, id, "99")
    };
    finder.ask(&backend, more("2"));
    std::thread::sleep(Duration::from_millis(60));
    host.history().print("t1", 100);
    assert_eq!(answer(&bar).1.map(|f| f.total), Ok(4));
    let never = |id| Ask {
        rows: 500,
        ..more(id)
    };
    for id in ["3", "4"] {
        finder.ask(&backend, never(id));
        assert_eq!(answer(&bar).1.map(|f| f.total), Ok(4));
    }
}

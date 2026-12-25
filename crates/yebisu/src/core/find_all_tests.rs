use super::*;
use crate::core_mock::Host;
use std::sync::Arc;

/// Three terminals: 300 lines, 50 lines, and one that never answers.
fn host() -> (Host, CoreBackend) {
    let host = Host::default();
    host.history().enable(100_000);
    host.history().print("t1", 300);
    host.history().print("t2", 50);
    host.history().silence("t3");
    host.set_live(&["t1", "t2", "t3"]);
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    (host, backend)
}

fn run_all(backend: &CoreBackend, query: &str) -> Vec<Entry> {
    let report = Arc::new(Report::default());
    let ask = AskAll {
        query: query.into(),
        report: Arc::downgrade(&report),
    };
    start(backend, ask);
    let until = Instant::now() + Duration::from_secs(20);
    let mut entries = Vec::new();
    loop {
        if let Some((more, done)) = report.take() {
            entries.extend(more);
            if done {
                return entries;
            }
        }
        assert!(Instant::now() < until, "the search goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn issue_1633_each_terminal_with_a_match_shows_its_newest_line() {
    let (host, backend) = host();
    let entries = run_all(&backend, "00049");
    let shown = |entry: &Entry| (entry.address.clone(), entry.outcome.clone());
    let found = |line: &str| Outcome::Found {
        total: 1,
        line: line.into(),
    };
    assert_eq!(
        entries.iter().map(shown).collect::<Vec<_>>(),
        [
            ("t1".into(), found("t1:0000049")),
            ("t2".into(), found("t2:0000049")),
            ("t3".into(), Outcome::NotSearched),
        ]
    );
    let entries = run_all(&backend, "t1:");
    assert!(
        matches!(&entries[0].outcome, Outcome::Found { total: 300, line } if line == "t1:0000299"),
        "{entries:?}"
    );
    // It only looked, and at the size each program draws at.
    let attaches = host.history().attaches("t1");
    let looked = |a: &crate::core_mock::history::Attach| (a.observe, a.history, a.cols, a.rows);
    assert_eq!(
        attaches.iter().map(looked).collect::<Vec<_>>(),
        [(true, 2_000, 80, 24); 2]
    );
}

/// Closing the list ends the reading of further terminals.
#[test]
fn issue_1633_a_closed_list_reads_no_further() {
    let (host, backend) = host();
    host.set_live(&["t3", "t1", "t2"]);
    let report = Arc::new(Report::default());
    let ask = AskAll {
        query: "t".into(),
        report: Arc::downgrade(&report),
    };
    let worker = std::thread::spawn(move || run(&backend, &ask).is_ok());
    let until = Instant::now() + Duration::from_secs(10);
    while host.history().attaches("t3").is_empty() {
        assert!(Instant::now() < until, "nothing was read");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(report);
    assert!(worker.join().is_ok_and(|ok| ok));
    assert!(host.history().attaches("t1").is_empty());
}

#[test]
fn issue_1633_a_terminal_shown_twice_is_read_once() {
    let listed: Vec<Terminal> = serde_json::from_value(serde_json::json!([
        {"address": "t1", "state": "live"},
        {"address": "t2", "state": "live",
            "foreground": {"argv": ["hc", "attach", "t1"], "name": "hc", "pid": 7}},
        {"address": "t3", "state": "finished"},
    ]))
    .unwrap_or_else(|e| panic!("{e}"));
    let read = open(&listed).map(|terminal| terminal.address.as_str());
    assert_eq!(read.collect::<Vec<_>>(), ["t1"]);
}

/// Over a slow link the screen comes after the history, frame by frame. The
/// newest rows are the ones that matter most.
#[test]
fn issue_1633_the_newest_rows_are_read_over_a_slow_link() {
    let host = Host::default();
    host.history().enable(100_000);
    host.history().print("t1", 3_000);
    host.history().pace(Duration::from_millis(50));
    host.set_live(&["t1"]);
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    let found = |total, line: &str| {
        let line = line.into();
        [Outcome::Found { total, line }]
    };
    let outcomes = |query| {
        let entries = run_all(&backend, query).into_iter();
        entries.map(|entry| entry.outcome).collect::<Vec<_>>()
    };
    assert_eq!(outcomes("0002999"), found(1, "t1:0002999"));
    assert_eq!(outcomes("t1:"), found(2_024, "t1:0002999"));
}

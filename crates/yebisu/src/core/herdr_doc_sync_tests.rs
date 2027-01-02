//! The `herdr-app` reader (#144 D2, AC1 and AC3): the first read, a doc
//! event or `missed` reads again, a change without an event stream is seen
//! within the poll period, and test builds read nothing unless asked.
use super::*;
use crate::core_mock::Host;
use serde_json::{Value, json};

/// Generous for a loaded shared host; the waits below are far shorter.
const BOUND: Duration = Duration::from_secs(10);

fn two_spaces() -> Value {
    serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"))
}

struct Running {
    host: Host,
    mailbox: DocMailbox,
    seen: u64,
    _reader: (DocSync, DocWriter),
}

fn start(host: Host, period: Duration) -> Running {
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let mailbox = DocMailbox::default();
    let reader = DocSync::start(
        DocPlan {
            source: DocSource::Core,
            period,
        },
        (&backend, "pro-dev-sync"),
        mailbox.clone(),
        Arc::new(Mutex::new(Live::default())),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap_or_else(|e| panic!("reader: {e}"))
    .unwrap_or_else(|| panic!("a Core plan reads"));
    Running {
        host,
        mailbox,
        seen: 0,
        _reader: reader,
    }
}

impl Running {
    /// The next snapshot matching `want`, within `within`.
    fn next(
        &mut self,
        within: Duration,
        want: impl Fn(&DocSnapshot) -> bool,
    ) -> Option<DocSnapshot> {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if let Some(snapshot) = self.mailbox.since(&mut self.seen)
                && want(&snapshot)
            {
                return Some(snapshot);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

fn version(want: u64) -> impl Fn(&DocSnapshot) -> bool {
    move |snapshot| snapshot.version == want
}

#[test]
fn initial_read_publishes_snapshot() {
    let host = Host::default();
    host.doc().set_silent(two_spaces());
    let mut running = start(host, Duration::from_secs(60));
    let snapshot = running
        .next(BOUND, version(1))
        .unwrap_or_else(|| panic!("no first read"));
    let Read::Readable(view) = &snapshot.read else {
        panic!("not readable: {:?}", snapshot.read);
    };
    let names = view
        .spaces
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["Build", ""]);
    assert_eq!(snapshot.live, ["t1", "t2"]);
    assert!(snapshot.names.is_empty(), "no host is asked in tests");
}

#[test]
fn null_document_reads_as_empty() {
    let mut running = start(Host::default(), Duration::from_secs(60));
    let snapshot = running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("no first read"));
    assert_eq!(snapshot.read, Read::Readable(View::default()));
}

#[test]
fn unreadable_document_is_reported() {
    let host = Host::default();
    host.doc().set_silent(
        serde_json::from_str(include_str!(
            "../../fixtures/herdr-app/unreadable-root.json"
        ))
        .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let mut running = start(host, Duration::from_secs(60));
    let snapshot = running
        .next(BOUND, version(1))
        .unwrap_or_else(|| panic!("no first read"));
    assert_eq!(snapshot.read, Read::Unreadable);
}

#[test]
fn doc_event_triggers_reread() {
    // The poll period is far longer than the wait: only the event can do it.
    let mut running = start(Host::default(), Duration::from_secs(60));
    running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("first"));
    let (writer, _) = running
        .host
        .recorded(false)
        .unwrap_or_else(|e| panic!("writer: {e}"));
    writer
        .core()
        .doc_set(herdr_doc::NAME, &two_spaces(), 0)
        .unwrap_or_else(|e| panic!("write: {e}"));
    let snapshot = running.next(Duration::from_secs(5), version(1));
    assert!(snapshot.is_some(), "the doc event did not reread");
}

#[test]
fn missed_triggers_reread() {
    let mut running = start(Host::default(), Duration::from_secs(60));
    running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("first"));
    // Negative control: a change without an event is not read yet.
    running.host.doc().set_silent(json!({"spaces": []}));
    assert!(
        running
            .next(Duration::from_millis(600), version(1))
            .is_none()
    );
    running.host.doc().missed();
    assert!(running.next(Duration::from_secs(5), version(1)).is_some());
}

#[test]
fn silent_change_is_seen_within_poll() {
    let host = Host::default();
    host.doc().refuse_events();
    let mut running = start(host, Duration::from_millis(200));
    running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("first"));
    running.host.doc().set_silent(json!({"spaces": []}));
    assert!(running.next(Duration::from_secs(2), version(1)).is_some());
}

#[test]
fn doc_poll_is_at_most_five_seconds() {
    // AC3: without events the document is followed within five seconds.
    assert!(DOC_POLL <= Duration::from_secs(5));
    assert!(EVENT_WAIT < DOC_POLL);
}

#[test]
fn test_builds_read_nothing_unless_asked() {
    // K6: transcript-exact tests (publication_probe) see no doc requests.
    assert!(matches!(DocPlan::default().source, DocSource::Off));
    let (backend, _) = Host::default()
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let reader = DocSync::start(
        DocPlan::default(),
        (&backend, "pro-dev-sync"),
        DocMailbox::default(),
        Arc::new(Mutex::new(Live::default())),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap_or_else(|e| panic!("reader: {e}"));
    assert!(reader.is_none());
}

#[test]
fn mailbox_hands_each_change_once() {
    let mailbox = DocMailbox::default();
    let snapshot = DocSnapshot {
        listed: Listed(Instant::now()),
        version: 1,
        read: Read::Unreadable,
        live: Vec::new(),
        busy: Vec::new(),
        names: BTreeMap::new(),
        stats: WriteStats::default(),
        seen: Default::default(),
        stranded: Vec::new(),
        unlabelled: Vec::new(),
    };
    let mut seen = 0;
    assert!(mailbox.since(&mut seen).is_none());
    assert!(mailbox.publish(snapshot.clone()));
    assert!(
        !mailbox.publish(snapshot.clone()),
        "the same read is no change"
    );
    assert_eq!(mailbox.since(&mut seen), Some(snapshot.clone()));
    assert!(mailbox.since(&mut seen).is_none());
    // Only a part of it could be taken: the same read again is news, once.
    mailbox.again();
    assert!(mailbox.publish(snapshot.clone()));
    assert!(!mailbox.publish(snapshot.clone()));
    assert_eq!(mailbox.since(&mut seen), Some(snapshot));
}

/// How a counting namer was called.
#[derive(Default)]
struct Asks {
    folders: Mutex<Vec<Vec<String>>>,
    running: std::sync::atomic::AtomicUsize,
    overlapped: AtomicBool,
}

/// A person with 26 unnamed spaces comes back to yebisu: the host is asked
/// for all of their names in one command, once per connection, whatever else
/// changes in the document.
#[test]
fn issue_2147_a_return_asks_the_host_once_for_all_folders() {
    let folders = (0..26)
        .map(|n| format!("/src/project-{n:02}"))
        .collect::<Vec<_>>();
    // One live terminal in each, so that no space counts as ended.
    let terminals = (0..27).map(|n| format!("t{n}")).collect::<Vec<_>>();
    let space = |n: usize, name: &str, folder: &str| {
        let tab = format!("tb{n}");
        let block = json!({
            "id": format!("p{n}"), "type": "block", "content": {"terminal": terminals[n]}
        });
        json!({"id": format!("sp{n}"), "name": name, "folder": folder, "tabs": [
            {"id": tab, "name": "", "root": {"id": tab, "type": "row", "children": [block]}}
        ]})
    };
    // The last space has a name; only that changes.
    let document = |named: &str| {
        let unnamed = folders.iter().enumerate();
        let mut spaces = unnamed
            .map(|(n, folder)| space(n, "", folder))
            .collect::<Vec<_>>();
        spaces.push(space(26, named, "/src/named"));
        json!({"spaces": spaces})
    };
    let host = Host::default();
    host.set_live(&terminals.iter().map(String::as_str).collect::<Vec<_>>());
    host.doc().set_silent(document("first"));
    let asks = Arc::new(Asks::default());
    for connection in 1..=2_usize {
        let counted = asks.clone();
        let namer: names::Namer = Box::new(move |_, folders, _| {
            if counted.running.fetch_add(1, Ordering::AcqRel) > 0 {
                counted.overlapped.store(true, Ordering::Release);
            }
            counted
                .folders
                .lock()
                .unwrap_or_else(|e| panic!("asks: {e}"))
                .push(folders.to_vec());
            std::thread::sleep(Duration::from_millis(50));
            counted.running.fetch_sub(1, Ordering::AcqRel);
            Some(
                folders
                    .iter()
                    .map(|folder| (folder.clone(), format!("top of {folder}")))
                    .collect(),
            )
        });
        let (backend, _) = host
            .recorded(false)
            .unwrap_or_else(|e| panic!("mock core: {e}"));
        let mailbox = DocMailbox::default();
        let reader = DocSync::start_naming(
            DocPlan {
                source: DocSource::Core,
                // Short, so that only the unchanged folders hold a second
                // question back, not the wait between two questions.
                period: Duration::from_millis(20),
            },
            (&backend, "pro-dev"),
            mailbox.clone(),
            Arc::new(Mutex::new(Live::default())),
            Arc::new(AtomicBool::new(false)),
            Some(namer),
        )
        .unwrap_or_else(|e| panic!("reader: {e}"))
        .unwrap_or_else(|| panic!("a Core plan reads"));
        let mut running = Running {
            host: host.clone(),
            mailbox,
            seen: 0,
            _reader: reader,
        };
        let first = running
            .next(BOUND, |snapshot| snapshot.names.len() == 26)
            .unwrap_or_else(|| panic!("no names on connection {connection}"));
        for change in 1..=3_u64 {
            running
                .host
                .doc()
                .set_external(document(&format!("change {connection}.{change}")));
            running
                .next(BOUND, version(first.version + change))
                .unwrap_or_else(|| panic!("change {change} was not read"));
        }
        drop(running);
        let asked = asks
            .folders
            .lock()
            .unwrap_or_else(|e| panic!("asks: {e}"))
            .clone();
        assert_eq!(asked.len(), connection, "one question per connection");
        assert!(asked.iter().all(|asked| *asked == folders));
    }
    assert!(!asks.overlapped.load(Ordering::Acquire));
}

#[test]
fn dropping_the_reader_ends_it_within_the_bound() {
    let running = start(Host::default(), Duration::from_millis(200));
    let started = Instant::now();
    drop(running);
    assert!(started.elapsed() < BOUND);
}

/// While a tab works, lists that fail and documents that change take no tab
/// off the strip.
#[test]
fn issue_843_tabs_stay_drawn_while_lists_fail() {
    use crate::core::{doc_tabs::DocTabs, store::Workspace};
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(two_spaces());
    let mut running = start(host, Duration::from_millis(100));
    let mut doc = DocTabs::default();
    let mut workspace = Workspace::default();
    let drawn = |workspace: &Workspace| {
        workspace
            .tabs
            .iter()
            .map(|tab| tab.label.clone())
            .collect::<Vec<_>>()
    };
    let first = running
        .next(BOUND, version(1))
        .unwrap_or_else(|| panic!("no first read"));
    assert!(doc.take(first, &mut workspace));
    assert_eq!(drawn(&workspace), ["1", "logs"]);
    running.host.doc().describe(
        "t1",
        json!({"foreground": {"pid": 9, "name": "cargo", "argv": ["cargo", "build"]}}),
    );
    let working = running
        .next(BOUND, |snapshot| snapshot.busy == ["t1"])
        .unwrap_or_else(|| panic!("t1 is not busy"));
    assert!(doc.take(working, &mut workspace));
    for change in 2..5 {
        // Each read of a new document gets no list.
        running.host.doc().fail_lists(1);
        let mut value = two_spaces();
        value["external"] = json!(change);
        running.host.doc().set_external(value);
        let snapshot = running
            .next(BOUND, version(change))
            .unwrap_or_else(|| panic!("version {change} was not read"));
        assert_eq!(snapshot.live, ["t1", "t2", "t30"], "version {change}");
        doc.take(snapshot, &mut workspace);
        assert_eq!(drawn(&workspace), ["1", "logs"], "version {change}");
    }
}

#[test]
fn issue_1915_a_replaced_connection_closes_while_a_read_waits() {
    let host = Host::default();
    let started = |held: bool| {
        if held {
            host.doc().hold_doc_get();
        }
        let (backend, _) = host
            .recorded(false)
            .unwrap_or_else(|e| panic!("mock core: {e}"));
        crate::core::Session::start_doc(
            "doc-reconnects".into(),
            1,
            Arc::new(Mutex::new(Live::default())),
            move || Ok(backend),
            None,
            crate::shell::single_pane::Mailbox::detached(),
            DocPlan {
                source: DocSource::Core,
                period: Duration::from_millis(100),
            },
        )
        .unwrap_or_else(|e| panic!("session: {e}"))
    };
    let reads = || {
        let methods = host.doc().methods();
        methods.iter().filter(|name| *name == "doc.get").count()
    };
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        // Shorter than the 10 s after which a read gives up by itself.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?}",
                host.history().connections()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    for _ in 0..4 {
        let before = reads();
        let session = started(true);
        wait("a read waits", &|| reads() > before);
        drop(session);
    }
    let _session = started(false);
    wait("only the last connection stays open", &|| {
        host.history().connections().len() == 1
    });
}

fn reads(running: &Running) -> usize {
    let methods = running.host.doc().methods();
    methods.iter().filter(|name| *name == "doc.get").count()
}

#[test]
fn issue_1283_an_unchanged_document_is_not_fetched_again() {
    let mut running = start(Host::default(), Duration::from_millis(200));
    running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("first"));
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(reads(&running), 1, "fetched again though nothing changed");
    // An event still brings a change at once.
    running.host.doc().set_external(two_spaces());
    assert!(running.next(Duration::from_secs(5), version(1)).is_some());
    assert_eq!(reads(&running), 2);
}

#[test]
fn issue_1283_an_ended_program_is_seen_without_the_document() {
    let host = Host::default();
    host.set_live(&["t1", "t9"]);
    let mut running = start(host, Duration::from_millis(200));
    running
        .next(BOUND, |snapshot| snapshot.live == ["t1", "t9"])
        .unwrap_or_else(|| panic!("first"));
    running.host.end("t9", "exited");
    let ended = running.next(Duration::from_secs(2), |snapshot| snapshot.live == ["t1"]);
    assert!(ended.is_some(), "the ended pane stayed until a safety read");
    assert_eq!(reads(&running), 1, "one small list was enough");
}

#[test]
fn issue_1283_a_lost_event_is_caught_by_the_safety_read() {
    let mut running = start(Host::default(), Duration::from_millis(100));
    running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("first"));
    running.host.doc().set_silent(json!({"spaces": []}));
    assert!(running.next(BOUND, version(1)).is_some());
}

#[test]
fn issue_1283_a_stream_that_lost_events_unsaid_is_not_trusted_for_a_minute() {
    // The safety read would come after 12 s.
    let mut running = start(Host::default(), Duration::from_secs(1));
    running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("first"));
    running.host.doc().set_silent(json!({"spaces": []}));
    running.host.set_live(&["t1", "t9"]);
    let live = running.next(Duration::from_secs(5), |snapshot| {
        snapshot.live == ["t1", "t9"] && snapshot.version == 1
    });
    assert!(live.is_some(), "the document waited for the safety read");
}

#[test]
fn issue_1283_an_ended_stream_is_replaced_and_misses_nothing() {
    // The safety read would come after 12 s.
    let mut running = start(Host::default(), Duration::from_secs(1));
    running
        .next(BOUND, version(0))
        .unwrap_or_else(|| panic!("first"));
    running.host.doc().end_streams();
    running.host.doc().set_silent(json!({"spaces": []}));
    let polled = running.next(Duration::from_secs(5), version(1));
    assert!(polled.is_some(), "the ended stream was still trusted");
    // The new stream brings the next change.
    let streams = || {
        let methods = running.host.doc().methods();
        let streams = methods.iter().filter(|name| *name == "events.subscribe");
        streams.count()
    };
    let deadline = Instant::now() + BOUND;
    while streams() < 2 {
        assert!(Instant::now() < deadline, "no new stream");
        std::thread::sleep(Duration::from_millis(5));
    }
    running.host.doc().set_external(two_spaces());
    assert!(running.next(Duration::from_secs(5), version(2)).is_some());
}

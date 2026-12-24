//! The `herdr-app` write path (#144 D4, AC2 and AC6-AC10): the version
//! check, applying the intent again to a newer document at most three times,
//! never the previous value under a newer version, nothing sent when a gate
//! or an unreadable document refuses it, one intent at a time, and the
//! worker's New tab, split, close and New space in a document space.
use super::*;
use crate::{
    core::{Command, Session},
    core_mock::Host,
};
use serde_json::{Value, json};

/// Generous for a loaded shared host; the waits below are far shorter.
const BOUND: Duration = Duration::from_secs(10);
/// The two spaces of `two-spaces.json`, and the first one's first tab.
const B1: &str = "sp00000000000000000000000000000015";
const TB15: &str = "tb00000000000000000000000000000015";

fn fixture(name: &str) -> Value {
    let text = match name {
        "two-spaces" => include_str!("../../fixtures/herdr-app/two-spaces.json"),
        "tree-mod" => include_str!("../../fixtures/herdr-app/tree-mod.json"),
        "unreadable-root" => include_str!("../../fixtures/herdr-app/unreadable-root.json"),
        _ => panic!("no fixture {name}"),
    };
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + BOUND;
    while !done() {
        assert!(Instant::now() < deadline, "{what} not within {BOUND:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A reader on its own (no worker): intents go straight to its queue.
struct Writing {
    host: Host,
    mailbox: DocMailbox,
    writer: DocWriter,
    _reader: DocSync,
}

fn writing(host: Host, name: &str) -> Writing {
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let mailbox = DocMailbox::default();
    let (reader, writer) = DocSync::start(
        DocPlan {
            source: DocSource::Core,
            period: Duration::from_secs(60),
        },
        (&backend, name),
        mailbox.clone(),
        Arc::new(Mutex::new(Live::default())),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap_or_else(|e| panic!("reader: {e}"))
    .unwrap_or_else(|| panic!("a Core plan reads"));
    Writing {
        host,
        mailbox,
        writer,
        _reader: reader,
    }
}

impl Writing {
    fn latest(&self) -> Option<DocSnapshot> {
        let mut seen = 0;
        self.mailbox.since(&mut seen)
    }

    /// Waits for the first read, sends `intents`, and returns the stats once
    /// they all finished.
    fn run(&self, intents: Vec<Intent>) -> WriteStats {
        wait_until("the first read", || self.latest().is_some());
        let count = intents.len() as u64;
        for intent in intents {
            self.writer
                .send(intent)
                .unwrap_or_else(|e| panic!("queue: {e}"));
        }
        wait_until("every intent finished", || {
            self.latest().is_some_and(|s| s.stats.finished == count)
        });
        self.latest()
            .map(|snapshot| snapshot.stats)
            .unwrap_or_default()
    }
}

fn rename(name: &str) -> Intent {
    Intent::RenameSpace {
        id: B1.into(),
        name: name.into(),
    }
}

fn seeded(name: &str) -> Host {
    let host = Host::default();
    host.doc().set_silent(fixture(name));
    host
}

#[test]
fn sends_original_version() {
    let writing = writing(seeded("two-spaces"), "pro-dev");
    let stats = writing.run(vec![rename("Alpha")]);
    assert_eq!(stats.last.as_deref(), Some("saved"));
    let sets = writing.host.doc().sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].1, 1, "the version the document was read at");
    assert_eq!(sets[0].0["spaces"][0]["name"], json!("Alpha"));
    // R1: the written document is read back.
    let latest = writing.latest().unwrap_or_else(|| panic!("snapshot"));
    assert_eq!(latest.version, 2);
}

#[test]
fn conflict_reapplies_intent_to_new_document() {
    let host = seeded("two-spaces");
    host.doc().conflict_next(1);
    let writing = writing(host, "pro-dev");
    let stats = writing.run(vec![rename("Alpha")]);
    assert_eq!((stats.last.as_deref(), stats.conflicts), (Some("saved"), 1));
    let sets = writing.host.doc().sets();
    assert_eq!(sets.len(), 2);
    assert_eq!(
        (sets[0].1, sets[1].1),
        (1, 2),
        "the second over the newer version"
    );
    // Applied to the newer document: both changes are in what was sent.
    assert_eq!(sets[1].0["external"], json!(1));
    assert_eq!(sets[1].0["spaces"][0]["name"], json!("Alpha"));
    assert_ne!(sets[0].0, sets[1].0);
    let (stored, _) = writing.host.doc().doc();
    assert_eq!(stored, sets[1].0);
}

#[test]
fn never_resends_previous_value() {
    // The document gets a newer version with the same value, unseen by the
    // reader: the conflict's read gives the value already sent once.
    let host = seeded("two-spaces");
    let writing = writing(host, "pro-dev");
    wait_until("the first read", || writing.latest().is_some());
    let (value, _) = writing.host.doc().doc();
    writing.host.doc().set_silent(value);
    let stats = writing.run(vec![rename("Alpha")]);
    assert_eq!(stats.last.as_deref(), Some("conflict-lost"));
    assert_eq!(stats.notice.as_deref(), Some(CHANGED_ELSEWHERE));
    let sets = writing.host.doc().sets();
    assert_eq!(sets.len(), 1, "the same value is not sent again: {sets:?}");
}

#[test]
fn three_conflicts_drop_and_notify() {
    let host = seeded("two-spaces");
    host.doc().conflict_next(5);
    let writing = writing(host, "pro-dev");
    let stats = writing.run(vec![rename("Alpha")]);
    assert_eq!(stats.last.as_deref(), Some("conflict-lost"));
    assert_eq!(stats.notice.as_deref(), Some(CHANGED_ELSEWHERE));
    let sets = writing.host.doc().sets();
    // Owner decision 5: three sends, not whatever the constant says.
    assert_eq!(sets.len(), 3, "at most three sends");
    for pair in sets.windows(2) {
        assert_ne!(pair[0].0, pair[1].0, "never the same value twice");
    }
    let (stored, _) = writing.host.doc().doc();
    assert_ne!(stored["spaces"][0]["name"], json!("Alpha"));
}

/// `intent` refused by a gate: nothing reaches the mock core.
fn refused(intent: Intent, gate: &str) {
    let writing = writing(seeded("two-spaces"), "pro-dev");
    let stats = writing.run(vec![intent]);
    assert_eq!(stats.last.as_deref(), Some(gate));
    assert!(stats.notice.is_some());
    assert!(
        writing.host.doc().sets().is_empty(),
        "{gate}: a doc.set was sent"
    );
}

#[test]
fn check_failure_sends_nothing_size() {
    let mut big = fixture("two-spaces");
    big["spaces"][0]["x"] = json!("x".repeat(herdr_doc::MAX_BYTES));
    refused(Intent::Replace(big), "check-failed:too-large");
}

#[test]
fn check_failure_sends_nothing_shape() {
    refused(
        Intent::Replace(json!({"spaces": {}})),
        "check-failed:unreadable",
    );
}

#[test]
fn check_failure_sends_nothing_path() {
    refused(
        Intent::RenameSpaceAlsoTouch {
            id: B1.into(),
            name: "Alpha".into(),
        },
        "check-failed:outside-path",
    );
}

#[test]
fn check_failure_sends_nothing_ids() {
    let mut root = fixture("two-spaces");
    root["spaces"][0]["tabs"][0]["root"]["id"] = json!("tbother");
    refused(Intent::Replace(root), "check-failed:root-id");
    let mut twin = fixture("two-spaces");
    let block = twin["spaces"][0]["tabs"][0]["root"]["children"][0].clone();
    if let Some(children) = twin["spaces"][0]["tabs"][0]["root"]["children"].as_array_mut() {
        let mut copy = block;
        copy["content"] = json!({"terminal": "t9"});
        children.push(copy);
    }
    refused(Intent::Replace(twin), "check-failed:duplicate-pane");
}

#[test]
fn unreadable_document_sends_no_doc_set() {
    let writing = writing(seeded("unreadable-root"), "pro-dev");
    let stats = writing.run(vec![
        rename("Alpha"),
        Intent::NewSpace {
            space_id: "spnew".into(),
            folder: "/tmp".into(),
            tab_id: "tbnew".into(),
            pane_id: "pnew".into(),
            terminal: "t9".into(),
        },
    ]);
    assert_eq!(stats.last.as_deref(), Some("not-readable"));
    assert!(writing.host.doc().sets().is_empty());
}

#[test]
fn unchanged_intent_sends_nothing() {
    let writing = writing(seeded("two-spaces"), "pro-dev");
    let stats = writing.run(vec![rename("Build")]);
    assert_eq!(stats.last.as_deref(), Some("unchanged"));
    assert!(writing.host.doc().sets().is_empty());
}

#[test]
fn second_intent_waits_for_first_result() {
    // D-6: the second is applied to the document the first produced.
    let writing = writing(seeded("two-spaces"), "pro-dev");
    let second = Intent::RenameTab {
        id: TB15.into(),
        name: "first".into(),
    };
    let stats = writing.run(vec![rename("Alpha"), second]);
    assert_eq!(stats.writes, 2);
    let sets = writing.host.doc().sets();
    assert_eq!((sets[0].1, sets[1].1), (1, 2));
    assert_eq!(sets[1].0["spaces"][0]["name"], json!("Alpha"));
}

#[test]
fn an_unsent_intent_is_applied_once_on_the_next_connection() {
    // D-7: the outcome of a write the connection lost is unknown; the next
    // reader of the host applies it once more, and an intent that landed is
    // `Unchanged` then.
    let host = seeded("two-spaces");
    unsent().insert("pro-dev-d7".into(), rename("Alpha"));
    let first = writing(host, "pro-dev-d7");
    wait_until("the unsent intent", || {
        first.latest().is_some_and(|s| s.stats.finished == 1)
    });
    assert_eq!(first.host.doc().sets().len(), 1);
    assert!(!unsent().contains_key("pro-dev-d7"));
    drop(first);
    let host = Host::default();
    host.doc().set_silent(fixture("two-spaces"));
    let landed = host.doc().doc().0;
    let mut renamed = landed;
    renamed["spaces"][0]["name"] = json!("Alpha");
    host.doc().set_silent(renamed);
    unsent().insert("pro-dev-d7b".into(), rename("Alpha"));
    let again = writing(host, "pro-dev-d7b");
    wait_until("the second reader's intent", || {
        again.latest().is_some_and(|s| s.stats.finished == 1)
    });
    let stats = again.latest().map(|s| s.stats).unwrap_or_default();
    assert_eq!(stats.last.as_deref(), Some("unchanged"));
    assert!(again.host.doc().sets().is_empty());
}

// The worker in a document space (#144 D4).

struct Worker {
    host: Host,
    session: Session,
    inbox: Arc<Mutex<Live>>,
}

fn worker(host: Host) -> Worker {
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let inbox = Arc::new(Mutex::new(Live::default()));
    let session = Session::start_doc(
        "pro-dev".into(),
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        DocPlan {
            source: DocSource::Core,
            period: Duration::from_millis(200),
        },
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let worker = Worker {
        host,
        session,
        inbox,
    };
    wait_until("the worker drew", || worker.live().connected);
    worker
}

impl Worker {
    fn live(&self) -> Live {
        self.inbox
            .lock()
            .map(|live| live.clone())
            .unwrap_or_default()
    }

    fn send(&self, command: Command) {
        self.session
            .send(command)
            .unwrap_or_else(|e| panic!("send: {e}"));
    }

    fn space_tabs(&self, space: usize) -> Vec<Value> {
        let (value, _) = self.host.doc().doc();
        value["spaces"][space]["tabs"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn labels_of(&self, terminal: &Value) -> Value {
        self.host
            .doc()
            .labels(terminal.as_str().unwrap_or_default())
    }
}

#[test]
fn new_tab_runs_terminal_with_labels() {
    let worker = worker(seeded("two-spaces"));
    worker.send(Command::NewTab);
    wait_until("the new tab in the document", || {
        worker.space_tabs(0).len() == 3
    });
    let tab = &worker.space_tabs(0)[2];
    let terminal = &tab["root"]["children"][0]["content"]["terminal"];
    assert_eq!(
        worker.labels_of(terminal),
        json!({"herdr.seen": "0", "herdr.space": B1, "herdr.tab": tab["id"]})
    );
    assert_eq!(tab["root"]["id"], tab["id"]);
    assert_eq!(worker.host.doc().sets().len(), 1);
}

#[test]
fn split_spawns_with_labels() {
    let worker = worker(seeded("two-spaces"));
    worker.send(Command::SplitInDirection(false));
    wait_until("the split in the document", || {
        worker.space_tabs(0)[0]["root"]["children"]
            .as_array()
            .is_some_and(|children| children.len() == 2)
    });
    let added = &worker.space_tabs(0)[0]["root"]["children"][1];
    assert_eq!(added["type"], json!("block"));
    let terminal = &added["content"]["terminal"];
    assert_eq!(
        worker.labels_of(terminal),
        json!({"herdr.seen": "0", "herdr.space": B1, "herdr.tab": TB15})
    );
}

#[test]
fn close_kills_without_doc_set() {
    // Decision 7, AC9: the terminal ends; the tree keeps its block.
    let worker = worker(seeded("two-spaces"));
    let (before, _) = worker.host.doc().doc();
    worker.send(Command::CloseTab(TB15.into()));
    let (probe, _) = worker
        .host
        .recorded(false)
        .unwrap_or_else(|e| panic!("probe: {e}"));
    wait_until("t1 ended", || {
        probe
            .core()
            .list(false)
            .is_ok_and(|list| list.terminals.iter().all(|t| t.address != "t1"))
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(worker.host.doc().sets().is_empty());
    assert_eq!(worker.host.doc().doc().0, before);
}

#[test]
fn new_doc_space_appends_space() {
    let worker = worker(seeded("two-spaces"));
    worker.send(Command::NewDocSpace);
    let spaces = |worker: &Worker| {
        let (value, _) = worker.host.doc().doc();
        value["spaces"].as_array().cloned().unwrap_or_default()
    };
    wait_until("the new space", || spaces(&worker).len() == 3);
    let space = &spaces(&worker)[2];
    assert_eq!(space["name"], json!(""));
    assert_eq!(space["folder"], json!("/tmp"), "the new terminal's folder");
    let terminal = &space["tabs"][0]["root"]["children"][0]["content"]["terminal"];
    assert_eq!(worker.labels_of(terminal)["herdr.space"], space["id"]);
}

#[test]
fn new_space_and_split_are_refused_where_nothing_can_be_written() {
    // Q6: no New space while the document is unreadable.
    let worker = worker(seeded("unreadable-root"));
    worker.send(Command::NewDocSpace);
    wait_until("the refusal", || {
        worker
            .live()
            .status
            .contains("Can't read the herdr-app layout; New space needs it")
    });
    assert!(worker.host.doc().sets().is_empty());
    // A tab whose tree yebisu cannot draw is not split (Design F).
    let worker = self::worker(seeded("tree-mod"));
    worker.send(Command::SplitInDirection(false));
    wait_until("the split refusal", || {
        worker.live().status.contains("can't be split on the iPad")
    });
    assert!(worker.host.doc().sets().is_empty());
}

/// #144 D3: Rename Space and Rename Tab through the worker. A stale write
/// re-applies the rename to the newer document (the other app's change and
/// the name both kept), over the newer version.
#[test]
fn rename_conflict_reapplies() {
    let worker = worker(seeded("two-spaces"));
    let space = worker.host.doc().doc().0["spaces"][0]["id"].clone();
    let id = space.as_str().unwrap_or_default().to_owned();
    worker.host.doc().conflict_next(1);
    worker.send(Command::RenameSpace {
        id,
        name: "ship".into(),
    });
    wait_until("the renamed space", || {
        worker.host.doc().doc().0["spaces"][0]["name"] == json!("ship")
    });
    let sets = worker.host.doc().sets();
    assert_eq!(sets.len(), 2, "{sets:?}");
    assert!(sets[1].1 > sets[0].1, "the second over the newer version");
    assert_eq!(sets[1].0["external"], json!(1));
    assert_ne!(sets[0].0, sets[1].0, "never the same value again");
}

/// "" is the automatic name: the tab's `name` becomes "" and nothing else
/// of the tab changes (Design E, AC5).
#[test]
fn rename_tab_to_empty_is_the_automatic_name() {
    let worker = worker(seeded("two-spaces"));
    let before = worker.host.doc().doc().0["spaces"][0]["tabs"][1].clone();
    let id = before["id"].as_str().unwrap_or_default().to_owned();
    worker.send(Command::RenameTab {
        id,
        name: String::new(),
    });
    wait_until("the automatic name", || {
        worker.host.doc().doc().0["spaces"][0]["tabs"][1]["name"] == json!("")
    });
    let mut after = worker.host.doc().doc().0["spaces"][0]["tabs"][1].clone();
    after["name"] = before["name"].clone();
    assert_eq!(after, before, "only the name changed");
    assert_eq!(worker.host.doc().sets().len(), 1);
}

/// A rename is refused with a reason, and nothing is written, when the
/// document cannot be read or no longer holds the space.
#[test]
fn rename_is_refused_where_nothing_can_be_written() {
    let worker = worker(seeded("unreadable-root"));
    worker.send(Command::RenameSpace {
        id: "sp00000000000000000000000000000015".into(),
        name: "ship".into(),
    });
    wait_until("the refusal", || {
        worker
            .live()
            .status
            .contains("Can't read the herdr-app layout; Rename needs it")
    });
    assert!(worker.host.doc().sets().is_empty());
    let worker = self::worker(seeded("two-spaces"));
    worker.send(Command::RenameTab {
        id: "tb000000000000000000000000000000ff".into(),
        name: "gone".into(),
    });
    wait_until("the refusal of an unknown tab", || {
        worker
            .live()
            .status
            .contains("no longer in the herdr-app layout")
    });
    assert!(worker.host.doc().sets().is_empty());
}

/// Whether the mock core still lists each of `addresses`, on a connection
/// of its own.
fn listed(host: &Host, addresses: &[&str]) -> Vec<bool> {
    let (probe, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("probe: {e}"));
    let list = probe
        .core()
        .list(false)
        .unwrap_or_else(|e| panic!("list: {e}"));
    addresses
        .iter()
        .map(|address| list.terminals.iter().any(|t| t.address == *address))
        .collect()
}

/// #231: Close Space through the worker writes the document once, without
/// the space and with the other space and its tabs as they were, and ends
/// the space's terminals, and no other.
#[test]
fn close_space_removes_it_and_ends_its_terminals() {
    let worker = worker(seeded("two-spaces"));
    let (before, _) = worker.host.doc().doc();
    let other = worker.host.recorded(false).map(|(probe, _)| probe);
    let other = other.unwrap_or_else(|e| panic!("probe: {e}"));
    let kept = other
        .core()
        .run(&Default::default())
        .unwrap_or_else(|e| panic!("run: {e}"));
    worker.send(Command::CloseDocSpace(B1.into()));
    wait_until("the closed space", || {
        worker.host.doc().doc().0["spaces"]
            .as_array()
            .is_some_and(|spaces| spaces.len() == 1)
    });
    let (after, _) = worker.host.doc().doc();
    let mut undone = after.clone();
    if let Some(spaces) = undone["spaces"].as_array_mut() {
        spaces.insert(0, before["spaces"][0].clone());
    }
    assert_eq!(undone, before, "only the closed space left the document");
    assert_eq!(after["spaces"][0], before["spaces"][1], "the other space");
    wait_until("t1 and t2 ended", || {
        listed(&worker.host, &["t1", "t2"]) == [false, false]
    });
    assert_eq!(
        listed(&worker.host, &[kept.address.as_str()]),
        [true],
        "a terminal of no closed space keeps running"
    );
    assert_eq!(worker.host.doc().sets().len(), 1, "one write");
}

/// Close Space is refused with a reason, and nothing is written or ended,
/// when the document cannot be read or no longer holds the space.
#[test]
fn close_space_is_refused_where_nothing_can_be_written() {
    let worker = worker(seeded("unreadable-root"));
    worker.send(Command::CloseDocSpace(B1.into()));
    wait_until("the refusal", || {
        worker
            .live()
            .status
            .contains("Can't read the herdr-app layout; Close needs it")
    });
    assert!(worker.host.doc().sets().is_empty());
    assert_eq!(listed(&worker.host, &["t1", "t2"]), [true, true]);
    let worker = self::worker(seeded("two-spaces"));
    worker.send(Command::CloseDocSpace(
        "sp000000000000000000000000000000ff".into(),
    ));
    wait_until("the refusal of an unknown space", || {
        worker
            .live()
            .status
            .contains("no longer in the herdr-app layout")
    });
    assert!(worker.host.doc().sets().is_empty());
    assert_eq!(listed(&worker.host, &["t1", "t2"]), [true, true]);
}

/// #1451: an agent on the host turns the drawn tab's row into a column. The
/// panes move and both terminals learn their new size, with no output needed.
#[test]
fn issue_1451_a_layout_rearranged_elsewhere_is_drawn_at_once() {
    let worker = worker(seeded("two-spaces"));
    worker.send(Command::SplitInDirection(false));
    let panes = |worker: &Worker| {
        let live = worker.live();
        let panes = live.surface.map(|surface| surface.panes.clone());
        let panes = panes.unwrap_or_default().into_iter();
        panes
            .map(|p| (p.rect.x, p.rect.y, p.inner_rect.width))
            .collect::<Vec<_>>()
    };
    wait_until("two panes side by side", || {
        let panes = panes(&worker);
        panes.len() == 2 && panes[1].0 > 0 && panes[1].1 == 0
    });
    wait_until("the split in the document", || {
        !worker.host.doc().sets().is_empty()
    });
    let narrow = panes(&worker)[0].2;
    let (mut value, _) = worker.host.doc().doc();
    value["spaces"][0]["tabs"][0]["root"]["type"] = json!("column");
    worker.host.doc().set_external(value);
    wait_until("the panes above each other", || {
        let panes = panes(&worker);
        panes.len() == 2 && panes[1].0 == 0 && panes[1].1 > 0
    });
    assert!(panes(&worker)[0].2 > narrow, "a pane keeps its old width");
    let resized = |id: &str| worker.host.doc().columns(id);
    wait_until("both terminals told of the full width", || {
        let ids = worker.space_tabs(0)[0]["root"]["children"].clone();
        let ids = ids.as_array().cloned().unwrap_or_default();
        ids.iter().all(|block| {
            let id = block["content"]["terminal"].as_str().unwrap_or_default();
            resized(id).is_some_and(|cols| cols > narrow)
        })
    });
}

fn label(worker: &Worker, address: &str, tab: &str) {
    let labels = json!({"herdr.space": B1, "herdr.tab": tab, "herdr.seen": "0"});
    worker.host.doc().record_labels(address, &labels);
}

/// #1814: `hc run` with labels starts terminals for a new tab while no Mac
/// app is open. The tab appears, once, and no other terminal is moved.
#[test]
fn issue_1814_a_terminal_a_tool_labelled_gets_its_tab() {
    const NEW: &str = "tb000000000000000000000000000000aa";
    let worker = worker(seeded("two-spaces"));
    label(&worker, "t9", NEW);
    label(&worker, "t11", NEW);
    // Not for this document: another space, another machine, no tab.
    let unknown = json!({"herdr.space": "spff", "herdr.tab": "tbff"});
    worker.host.doc().record_labels("t12", &unknown);
    label(&worker, "box/t9", "tb000000000000000000000000000000bb");
    worker
        .host
        .set_live(&["t1", "t2", "t30", "t9", "t10", "t11", "t12", "box/t9"]);
    wait_until("the labelled terminals in one new tab", || {
        worker.space_tabs(0).len() == 3
            && worker.host.doc().named_terminals().contains(&"t11".into())
    });
    let tab = &worker.space_tabs(0)[2];
    assert_eq!(tab["id"], json!(NEW));
    let blocks = tab["root"]["children"].as_array().map(Vec::len);
    assert_eq!(blocks, Some(2), "{tab}");
    let written = worker.host.doc().sets().len();
    assert_eq!(written, 2, "one write for each terminal");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(worker.host.doc().sets().len(), written);
    let named = worker.host.doc().named_terminals();
    for other in ["t10", "t12", "box/t9"] {
        assert!(!named.contains(&other.to_owned()), "{other} was moved");
    }
}

fn tabs_with(worker: &Worker, id: &str) -> usize {
    let (value, _) = worker.host.doc().doc();
    let spaces = value["spaces"].as_array().into_iter().flatten();
    let tabs = spaces.flat_map(|space| space["tabs"].as_array().into_iter().flatten());
    tabs.filter(|tab| tab["id"] == json!(id)).count()
}

/// Two terminals labelled for one new tab, and our write of the first held.
fn a_held_adoption(tab: &str) -> Worker {
    let worker = worker(seeded("two-spaces"));
    label(&worker, "t9", tab);
    label(&worker, "t11", tab);
    worker.host.doc().hold_sets();
    worker.host.set_live(&["t1", "t2", "t30", "t9", "t11"]);
    wait_until("our write waits", || worker.host.doc().waiting_sets() == 1);
    worker
}

fn both_in_one_tab(worker: &Worker, tab: &str) {
    wait_until("both terminals have a place", || {
        let named = worker.host.doc().named_terminals();
        ["t9", "t11"].iter().all(|t| named.contains(&(*t).into()))
    });
    assert_eq!(tabs_with(worker, tab), 1, "tabs with one id");
}

/// #1814: another client makes the labelled tab while our write is on its way.
#[test]
fn issue_1814_two_apps_make_a_labelled_tab_once() {
    const NEW: &str = "tb000000000000000000000000000000aa";
    let worker = a_held_adoption(NEW);
    let (mut value, _) = worker.host.doc().doc();
    let theirs = json!({"id": NEW, "name": "", "root": {"id": NEW, "type": "row", "children": [
        {"id": "p11", "type": "block", "content": {"terminal": "t11"}}]}});
    if let Some(tabs) = value["spaces"][0]["tabs"].as_array_mut() {
        tabs.push(theirs);
    }
    worker.host.doc().set_external(value);
    worker.host.doc().release_sets();
    both_in_one_tab(&worker, NEW);
}

/// #1814: the terminal list fails once after the first of two is taken in.
#[test]
fn issue_1814_a_failed_list_makes_no_second_tab() {
    const NEW: &str = "tb000000000000000000000000000000aa";
    let worker = a_held_adoption(NEW);
    worker.host.doc().fail_lists(1);
    worker.host.doc().release_sets();
    both_in_one_tab(&worker, NEW);
}

/// #1814: another app closes a tab whose program is slow to end.
#[test]
fn issue_1814_a_tab_closed_elsewhere_stays_closed() {
    let worker = worker(seeded("two-spaces"));
    label(&worker, "t2", "tb00000000000000000000000000000016");
    worker.host.set_live(&["t1", "t2", "t30"]);
    let reads = || {
        let methods = worker.host.doc().methods();
        let lists = methods.iter().filter(|m| *m == "terminal.list");
        lists.count()
    };
    let before = reads();
    wait_until("the tab was read", || reads() >= before + 2);
    let (mut value, _) = worker.host.doc().doc();
    if let Some(tabs) = value["spaces"][0]["tabs"].as_array_mut() {
        tabs.truncate(1);
    }
    worker.host.doc().set_external(value);
    // Longer than the wait for the app that started a terminal.
    let before = reads();
    wait_until("five more reads", || reads() >= before + 5);
    assert!(worker.host.doc().sets().is_empty(), "the tab was put back");
}

fn focused(worker: &Worker) -> Option<String> {
    let shown = worker.live().snapshot?;
    shown.focused_pane_id.clone()
}

/// A drawn tab of two panes, `t1` and a new one, which has the focus.
fn two_panes() -> (Worker, Option<String>) {
    let worker = worker(seeded("two-spaces"));
    let first = focused(&worker);
    worker.send(Command::SplitInDirection(false));
    wait_until("the split in the document", || {
        !worker.host.doc().sets().is_empty()
    });
    wait_until("the new pane has the focus", || {
        focused(&worker).is_some_and(|pane| Some(pane) != first)
    });
    let focus = focused(&worker);
    (worker, focus)
}

/// #1814: keys go on to the pane the person types in when a tool's terminal
/// joins its tab.
#[test]
fn issue_1814_the_focus_stays_when_a_terminal_joins_the_tab() {
    let (worker, focus) = two_panes();
    let mut live = worker.host.doc().named_terminals();
    label(&worker, "t9", TB15);
    live.push("t9".into());
    let live = live.iter().map(String::as_str).collect::<Vec<_>>();
    worker.host.set_live(&live);
    wait_until("three panes drawn", || {
        let surface = worker.live().surface;
        surface.is_some_and(|surface| surface.panes.len() == 3)
    });
    assert_eq!(focused(&worker), focus);
}

/// #1451: an agent swaps the panes; the focus goes with its terminal.
#[test]
fn issue_1451_the_focus_follows_a_pane_moved_elsewhere() {
    let (worker, second) = two_panes();
    // The first pane, so that "the first one" is wrong after the swap.
    worker.send(Command::Focus(0));
    wait_until("the first pane has the focus", || {
        focused(&worker) != second
    });
    let focus = focused(&worker);
    let left = |worker: &Worker| {
        let panes = worker.live().surface.map(|surface| surface.panes.clone());
        let panes = panes.unwrap_or_default();
        panes
            .iter()
            .find(|pane| pane.rect.x == 0)
            .map(|pane| pane.pane_id.clone())
    };
    assert_eq!(
        left(&worker),
        focus,
        "fixture: the first pane is on the left"
    );
    let (mut value, _) = worker.host.doc().doc();
    if let Some(panes) = value["spaces"][0]["tabs"][0]["root"]["children"].as_array_mut() {
        panes.reverse();
    }
    worker.host.doc().set_external(value);
    wait_until("the panes changed places", || left(&worker) == second);
    assert_eq!(focused(&worker), focus);
}

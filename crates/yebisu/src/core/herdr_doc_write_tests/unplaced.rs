//! Reports about terminals in no tab of the document: where one opened from
//! the iPad goes, and what becomes of one whose tab was not saved. Also the
//! folder of a new terminal after the pane in use moved.
use super::*;
use crate::core::{SessionInfo, SessionTarget};

const B2: &str = "sp00000000000000000000000000000016";

fn row(worker: &Worker) -> Option<SessionInfo> {
    let epoch = worker.live().input_epoch;
    let rows = worker.session.sessions(epoch);
    rows.into_iter().find(|row| row.name == "default")
}

fn selected(worker: &Worker) -> Option<String> {
    row(worker)?.doc?.selected
}

fn local(worker: &Worker) -> Option<Vec<Vec<String>>> {
    Some(row(worker)?.doc?.local)
}

fn tab_in_use(worker: &Worker) -> Option<Vec<String>> {
    let tab = row(worker)?.tabs.into_iter().find(|tab| tab.active)?;
    Some(tab.panes)
}

/// The live terminals a second connection lists, with their space label.
fn running(host: &Host) -> Vec<(String, Option<String>)> {
    let (probe, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("probe: {e}"));
    let list = probe
        .core()
        .list(false)
        .unwrap_or_else(|e| panic!("list: {e}"));
    let terminals = list.terminals.into_iter();
    terminals
        .map(|t| (t.address, t.labels.get("herdr.space").cloned()))
        .collect()
}

/// A sub-agent in no tab opens beside the terminal that started it, however
/// far up, in that one's space and not in the space on screen.
#[test]
fn issue_1980_a_sub_agent_opens_in_its_parents_space() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30", "t8", "t9"]);
    host.doc().describe("t8", json!({"parent": "t1"}));
    host.doc().describe("t9", json!({"parent": "t8"}));
    let worker = worker(host);
    worker.send(Command::SelectDocSpace(Some(B2.into())));
    wait_until("the second space", || {
        selected(&worker).as_deref() == Some(B2)
    });
    let other = worker.space_tabs(1);
    worker.send(Command::FocusAddress("t9".into()));
    // Asked again before the document has it: still one tab.
    worker.send(Command::FocusAddress("t9".into()));
    wait_until("t9 drawn", || {
        tab_in_use(&worker).is_some_and(|panes| panes == ["t9"])
    });
    assert_eq!(selected(&worker).as_deref(), Some(B1));
    assert_eq!(local(&worker), Some(Vec::new()), "no iPad-only tab");
    let tabs = worker.space_tabs(0);
    assert_eq!(tabs.len(), 3);
    let block = &tabs[2]["root"]["children"][0];
    assert_eq!(block["content"]["terminal"], json!("t9"));
    assert_eq!(worker.space_tabs(1), other, "the other space is unchanged");
}

/// Without a parent in a space, or with parents in a circle, it opens in a
/// tab of the iPad's own, and nothing is written.
#[test]
fn issue_1980_a_terminal_without_a_placed_parent_stays_on_the_ipad() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30", "t8", "t9"]);
    host.doc().describe("t8", json!({"parent": "t9"}));
    host.doc().describe("t9", json!({"parent": "t8"}));
    let worker = worker(host);
    worker.send(Command::FocusAddress("t9".into()));
    wait_until("t9 drawn", || {
        tab_in_use(&worker).is_some_and(|panes| panes == ["t9"])
    });
    assert_eq!(selected(&worker), None);
    assert!(worker.host.doc().sets().is_empty());
}

/// A new tab and a split start where the pane in use went, also after it
/// stopped telling; the space's folder is only the last resort.
#[test]
fn issue_1455_new_terminals_start_where_the_pane_in_use_went() {
    let mut value = fixture("two-spaces");
    value["spaces"][0]["folder"] = json!("/repo-a");
    let at = |folder: &str| json!({"foreground": {"pid": 7, "name": "zsh", "cwd": folder}});
    // The focused terminal, the space's first one, then the folder asked.
    let cases = [
        (
            json!({"cwd": "/repo-a", "foreground": at("/repo-b")["foreground"]}),
            None,
            "/repo-b",
        ),
        (json!({"cwd": ""}), None, "/repo-a"),
        (json!({"cwd": ""}), Some("/repo-c"), "/repo-c"),
    ];
    for (used, first, want) in cases {
        let host = Host::default();
        host.set_live(&["t1", "t2", "t30"]);
        host.doc().set_silent(value.clone());
        // t2 is in use in its own tab; t1 is the space's first terminal.
        host.doc().describe("t2", used);
        let first = first.map_or_else(|| json!({"cwd": ""}), at);
        host.doc().describe("t1", first);
        let worker = worker(host);
        worker.send(Command::FocusAddress("t2".into()));
        worker.send(Command::NewTab);
        wait_until("the new tab's terminal", || {
            worker.host.doc().runs().len() == 1
        });
        worker.send(Command::FocusAddress("t2".into()));
        worker.send(Command::SplitInDirection(false));
        wait_until("the split's terminal", || {
            worker.host.doc().runs().len() == 2
        });
        for run in worker.host.doc().runs() {
            assert_eq!(run["cwd"], json!(want));
        }
    }
}

/// #2069: the program in use hides its folder. New terminals start where it
/// was seen last, not where the terminal began.
#[test]
fn issue_2069_new_terminals_start_in_the_folder_seen_last() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().describe(
        "t1",
        json!({"cwd": "/w/a", "foreground": {"pid": 7, "name": "zsh", "cwd": "/w/b"}}),
    );
    let worker = worker(host);
    worker
        .host
        .doc()
        .describe("t1", json!({"foreground": null}));
    // Several reads later, none of which says where it is.
    std::thread::sleep(Duration::from_millis(700));
    worker.send(Command::NewTab);
    wait_until("the terminal", || worker.host.doc().runs().len() == 1);
    assert_eq!(worker.host.doc().runs()[0]["cwd"], json!("/w/b"));
}

/// A session opened from a listed space, as the sidebar does.
fn listed(host: Host) -> Worker {
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let core = backend.core().hello().core.id.clone();
    let inbox = Arc::new(Mutex::new(Live::default()));
    let session = Session::start_worker(
        SessionTarget {
            host: own_name(),
            name: "default".into(),
            focus: None,
            expected_core_id: Some(core),
            initial_doc_selection: None,
        },
        (1, inbox.clone()),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        (
            crate::core::status::PollPlan::default(),
            DocPlan {
                source: DocSource::Core,
                period: Duration::from_millis(200),
            },
        ),
        Default::default(),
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

/// A terminal parked on the desktop has no tab and no label. Opening the
/// session does not put it back into one, nor into the document.
#[test]
fn issue_1976_a_parked_terminal_stays_parked() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30", "t9"]);
    let worker = listed(host);
    wait_until("the first space", || {
        selected(&worker).as_deref() == Some(B1)
    });
    // Several reads later too.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(local(&worker), Some(Vec::new()));
    assert!(worker.host.doc().sets().is_empty());
    assert!(running(&worker.host).iter().any(|(t, _)| t == "t9"));
}

/// Where the official app keeps no space, a running terminal is in none
/// because there is none: each still gets a tab.
#[test]
fn issue_1976_without_spaces_every_terminal_is_shown() {
    let host = Host::default();
    host.set_live(&["t1", "t2"]);
    let worker = listed(host);
    wait_until("both", || {
        row(&worker).is_some_and(|row| {
            let panes = row.tabs.into_iter().flat_map(|tab| tab.panes);
            panes.collect::<Vec<_>>() == ["t1", "t2"]
        })
    });
}

/// A new space or tab that could not be saved leaves no terminal running
/// that nobody sees, and says that it was not saved.
#[test]
fn issue_1960_a_space_that_is_not_saved_leaves_no_terminal() {
    for command in [Command::NewDocSpace, Command::NewTab] {
        let host = seeded("two-spaces");
        host.set_live(&["t1", "t2", "t30"]);
        host.doc().conflict_next(5);
        let worker = worker(host);
        worker.send(command);
        wait_until("the notice", || {
            worker.live().status.contains(CHANGED_ELSEWHERE)
        });
        wait_until("its terminal ended", || running(&worker.host).len() == 3);
        assert_eq!(worker.host.doc().runs().len(), 1, "it did start");
        let (value, _) = worker.host.doc().doc();
        assert_eq!(value["spaces"].as_array().map(Vec::len), Some(2));
        assert_eq!(worker.space_tabs(0).len(), 2);
    }
}

/// An intent about a terminal that ran before ends nothing.
#[test]
fn issue_1960_a_terminal_that_ran_before_is_never_ended() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30", "t9"]);
    host.doc().describe("t9", json!({"parent": "t1"}));
    host.doc().conflict_next(5);
    let worker = worker(host);
    worker.send(Command::FocusAddress("t9".into()));
    wait_until("the notice", || {
        worker.live().status.contains(CHANGED_ELSEWHERE)
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(running(&worker.host).len(), 4);
}

/// The spaces vanish while connected: the terminals an app labelled for
/// them are tabs again, and the document is not written.
#[test]
fn issue_1875_the_reader_finds_terminals_that_lost_their_space() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30", "t9"]);
    for (terminal, space, tab) in [("t1", B1, "a"), ("t2", B1, "b"), ("t30", B2, "c")] {
        let labels = json!({"labels": {"herdr.space": space, "herdr.tab": tab}});
        host.doc().describe(terminal, labels);
    }
    let worker = worker(host);
    worker.host.doc().set_external(json!({"spaces": []}));
    let want = ["t1", "t2", "t30"].map(|t| vec![t.to_owned()]).to_vec();
    wait_until("three tabs", || local(&worker) == Some(want.clone()));
    assert!(worker.host.doc().sets().is_empty());
}

/// herdr-app #1251: a pane its tab hides ends with the tab, so no tab with
/// only that pane comes back.
#[test]
fn issue_1251_closing_a_tab_ends_the_panes_it_hides() {
    let mut value = fixture("two-spaces");
    let children = &mut value["spaces"][0]["tabs"][0]["root"]["children"];
    if let Some(children) = children.as_array_mut() {
        children.push(json!({"id": "ph", "type": "block", "hidden": true,
            "content": {"terminal": "t9"}}));
    }
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30", "t9"]);
    host.doc().set_silent(value);
    let worker = worker(host);
    wait_until("t1 alone", || {
        tab_in_use(&worker).is_some_and(|panes| panes == ["t1"])
    });
    worker.send(Command::CloseTab(TB15.into()));
    wait_until("both ended", || {
        let left = running(&worker.host).into_iter().map(|(t, _)| t);
        left.collect::<Vec<_>>() == ["t2", "t30"]
    });
}

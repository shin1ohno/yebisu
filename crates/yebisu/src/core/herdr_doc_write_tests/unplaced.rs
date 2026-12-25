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
    // Several reads later too: a write would come after the tab.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(selected(&worker), None);
    assert_eq!(local(&worker), Some(vec![vec!["t9".to_owned()]]));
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
    for command in [Command::NewDocSpace(1), Command::NewTab] {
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
    // Not before the person was asked about it.
    for hidden in [None, Some(vec!["t8".to_owned()])] {
        let id = TB15.to_owned();
        worker.send(match hidden {
            None => Command::CloseTab(id),
            Some(hidden) => Command::CloseTabHiding { id, hidden },
        });
        wait_until("the refusal", || {
            worker.live().status.contains("hides panes")
        });
        assert_eq!(running(&worker.host).len(), 4);
        worker.send(Command::FocusAddress("t1".into()));
        wait_until("the status goes", || {
            !worker.live().status.contains("hides panes")
        });
    }
    worker.send(Command::CloseTabHiding {
        id: TB15.into(),
        hidden: vec!["t9".into()],
    });
    wait_until("both ended", || {
        let left = running(&worker.host).into_iter().map(|(t, _)| t);
        left.collect::<Vec<_>>() == ["t2", "t30"]
    });
}

/// The layout cannot be read when the write of the new tab ends: nobody can
/// say that its terminal is in no tab. It runs on, and has a tab once the
/// layout is back.
#[test]
fn issue_1960_a_terminal_survives_a_layout_that_cannot_be_read() {
    let worker = worker(seeded("two-spaces"));
    worker.host.doc().hold_sets();
    worker.send(Command::NewTab);
    wait_until("its write", || worker.host.doc().waiting_sets() == 1);
    worker.host.doc().set_silent(fixture("unreadable-root"));
    worker.host.doc().release_sets();
    wait_until("the notice", || {
        worker
            .live()
            .status
            .contains("the iPad change was not sent")
    });
    std::thread::sleep(Duration::from_millis(500));
    let new = running(&worker.host).into_iter().map(|(t, _)| t);
    let new = new.filter(|t| !["t1", "t2", "t30"].contains(&t.as_str()));
    let new = new.collect::<Vec<_>>();
    assert_eq!(new.len(), 1, "still running");
    worker.host.doc().set_external(fixture("two-spaces"));
    // Its space is there again, so it gets its own tab there (`adopt`).
    wait_until("a tab of its own", || {
        let tabs = worker.space_tabs(0);
        let tab = tabs.last().map(|tab| &tab["root"]["children"][0]);
        tab.is_some_and(|pane| pane["content"]["terminal"] == json!(new[0]))
    });
    assert_eq!(local(&worker), Some(Vec::new()), "and only there");
}

/// The official app takes the new terminal into the layout by its labels
/// before the iPad's own write lands: it is theirs now.
#[test]
fn issue_1960_a_terminal_another_app_placed_meanwhile_is_not_ended() {
    let worker = worker(seeded("two-spaces"));
    worker.host.doc().hold_sets();
    worker.send(Command::NewTab);
    wait_until("its write", || worker.host.doc().waiting_sets() == 1);
    let live = running(&worker.host).into_iter().map(|(t, _)| t);
    let new = live
        .into_iter()
        .find(|t| !["t1", "t2", "t30"].contains(&t.as_str()));
    let new = new.unwrap_or_else(|| panic!("no new terminal"));
    let mut value = fixture("two-spaces");
    let mut tab = value["spaces"][1]["tabs"][0].clone();
    tab["id"] = json!("tbtheirs");
    tab["root"] = json!({"id": "tbtheirs", "type": "row", "children": [
        {"id": "ptheirs", "type": "block", "content": {"terminal": new}}]});
    if let Some(tabs) = value["spaces"][1]["tabs"].as_array_mut() {
        tabs.push(tab);
    }
    worker.host.doc().set_silent(value.clone());
    worker.host.doc().release_sets();
    std::thread::sleep(Duration::from_millis(700));
    assert!(running(&worker.host).iter().any(|(t, _)| *t == new));
    assert_eq!(worker.host.doc().doc().0, value, "placed once");
}

/// The official app labels a terminal with the tab the iPad made for it.
/// Out of its tab and opened again, it still is one that ran before.
#[test]
fn issue_1960_a_terminal_opened_again_is_never_ended() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30", "t9"]);
    host.doc().describe("t9", json!({"parent": "t1"}));
    let worker = worker(host);
    worker.send(Command::FocusAddress("t9".into()));
    wait_until("t9 drawn", || {
        tab_in_use(&worker).is_some_and(|panes| panes == ["t9"])
    });
    let tab = worker.space_tabs(0)[2]["id"].clone();
    let labels = json!({"labels": {"herdr.tab": tab}});
    worker.host.doc().describe("t9", labels);
    worker.host.doc().set_external(fixture("two-spaces"));
    wait_until("t9 in no space", || {
        row(&worker).is_some_and(|row| row.doc.is_some_and(|doc| doc.unplaced.is_some()))
    });
    worker.host.doc().conflict_next(5);
    worker.send(Command::FocusAddress("t9".into()));
    wait_until("the notice", || {
        worker.live().status.contains(CHANGED_ELSEWHERE)
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(running(&worker.host).len(), 4);
}

/// The layout cannot be read when the session starts, so every terminal has
/// a tab. That was a guess: once the layout answers, the parked terminal is
/// in no space again, stays on screen, and is not moved into the document.
#[test]
fn issue_1976_a_layout_read_late_moves_no_parked_terminal() {
    let host = seeded("unreadable-root");
    host.set_live(&["t1", "t2", "t30", "t9"]);
    let worker = listed(host);
    wait_until("a tab for each", || {
        row(&worker).is_some_and(|row| row.tabs.len() == 4)
    });
    worker.send(Command::FocusAddress("t9".into()));
    wait_until("t9 drawn", || {
        tab_in_use(&worker).is_some_and(|panes| panes == ["t9"])
    });
    worker.host.doc().set_external(fixture("two-spaces"));
    wait_until("the spaces", || selected(&worker).is_some());
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(local(&worker), Some(Vec::new()));
    assert_eq!(selected(&worker).as_deref(), Some(crate::core::UNPLACED));
    assert_eq!(tab_in_use(&worker), Some(vec!["t9".to_owned()]));
    assert!(worker.host.doc().sets().is_empty(), "written");
}

/// The hosts of these tests stay as they are, however long a test takes:
/// every terminal their document names is live (`ended_spaces`).
#[test]
fn a_seeded_document_is_not_written_by_itself() {
    let worker = worker(seeded("two-spaces"));
    std::thread::sleep(Duration::from_millis(900));
    let sets = worker.host.doc().sets();
    assert!(sets.is_empty(), "{sets:?}");
}

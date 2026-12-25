//! Reopen (herdr-app #1243) and Move Tab (#1003) through the worker. What
//! was closed is kept for each host, so every test here has its own.
use super::*;

const TB16: &str = "tb00000000000000000000000000000016";
const API: &str = "/src/api";
const WEB: &str = "/src/web";

/// `two-spaces` whose first tab is named and holds `t1` beside `t3`.
fn split_tab() -> Host {
    let mut value = fixture("two-spaces");
    let tab = &mut value["spaces"][0]["tabs"][0];
    tab["name"] = json!("api");
    let children = json!([
        {"id": "pleft", "type": "block", "content": {"terminal": "t1"}, "size": {"weight": 3.0}},
        {"id": "pright", "type": "block", "content": {"terminal": "t3"}, "size": {"weight": 1.0}},
    ]);
    tab["root"]["children"] = children;
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3", "t30"]);
    host.doc().set_silent(value);
    host.doc().describe("t1", json!({"cwd": API}));
    let foreground = json!({"pid": 7, "name": "vim", "cwd": WEB});
    host.doc()
        .describe("t3", json!({"cwd": API, "foreground": foreground}));
    host
}

fn terminal_id(address: &str) -> sheprd_backend::TerminalId {
    sheprd_backend::TerminalId::new(address).unwrap_or_else(|e| panic!("{address}: {e}"))
}

/// The session's own row once it is published for the live state.
fn tabs(worker: &Worker) -> Vec<crate::core::TabInfo> {
    let epoch = worker.live().input_epoch;
    let mut rows = worker.session.sessions(epoch).into_iter();
    let row = rows.find(|row| row.name == "default");
    row.map(|row| row.tabs).unwrap_or_default()
}

fn ids(worker: &Worker) -> Vec<String> {
    tabs(worker).into_iter().map(|tab| tab.id).collect()
}

fn in_use(worker: &Worker) -> Option<(String, Vec<String>)> {
    let mut tabs = tabs(worker).into_iter();
    tabs.find(|tab| tab.active).map(|tab| (tab.id, tab.panes))
}

/// The folder each `terminal.run` after the first `skip` asked for.
fn folders(worker: &Worker, skip: usize) -> Vec<Value> {
    let runs = worker.host.doc().runs().into_iter().skip(skip);
    runs.map(|run| run["cwd"].clone()).collect()
}

#[test]
fn issue_1243_a_closed_tab_comes_back_with_its_name_splits_and_folders() {
    let worker = worker_on("reopen-tab", split_tab());
    let before = worker.space_tabs(0);
    worker.send(Command::CloseTab(TB15.into()));
    wait_until("the tab gone", || {
        ids(&worker) == [TB16] && listed(&worker.host, &["t1", "t3"]) == [false, false]
    });
    worker.send(Command::Reopen);
    wait_until("the tab back", || ids(&worker) == [TB15, TB16]);
    assert_eq!(folders(&worker, 0), [json!(API), json!(WEB)]);
    let after = worker.space_tabs(0);
    let panes = |index: usize| {
        let address = &after[0]["root"]["children"][index]["content"]["terminal"];
        address.as_str().unwrap_or_default().to_owned()
    };
    let mut expected = before.clone();
    for index in [0, 1] {
        expected[0]["root"]["children"][index]["content"]["terminal"] = json!(panes(index));
    }
    assert_eq!(after, expected, "the name, the place and the sizes");
    assert_eq!(
        listed(&worker.host, &[&panes(0), &panes(1)]),
        [true, true],
        "two new shells"
    );
    assert_eq!(
        worker.labels_of(&json!(panes(1)))["herdr.tab"],
        json!(TB15),
        "the official app knows whose it is"
    );
    wait_until("the user is in it", || {
        in_use(&worker) == Some((TB15.into(), vec![panes(0), panes(1)]))
    });
    // Nothing else was closed.
    let (value, runs) = (worker.host.doc().doc(), worker.host.doc().runs().len());
    worker.send(Command::Reopen);
    wait_until("the reason", || {
        worker.live().status.contains("Nothing closed here")
    });
    assert_eq!(worker.host.doc().doc(), value);
    assert_eq!(worker.host.doc().runs().len(), runs);
}

/// The app that draws the same document took the ended tab out of it.
#[test]
fn issue_1243_a_tab_another_app_removed_comes_back_too() {
    let worker = worker_on("reopen-removed", split_tab());
    worker.send(Command::CloseTab(TB15.into()));
    wait_until("the tab gone", || ids(&worker) == [TB16]);
    let (mut value, _) = worker.host.doc().doc();
    value["spaces"][0]["tabs"]
        .as_array_mut()
        .map(|t| t.remove(0));
    worker.host.doc().set_external(value);
    std::thread::sleep(Duration::from_millis(500));
    worker.send(Command::Reopen);
    wait_until("the tab back", || ids(&worker) == [TB15, TB16]);
    let tab = &worker.space_tabs(0)[0];
    assert_eq!(tab["name"], json!("api"));
    let children = &tab["root"]["children"];
    let sizes = [0, 1].map(|index| children[index]["size"]["weight"].clone());
    assert_eq!(sizes, [json!(3.0), json!(1.0)]);
}

#[test]
fn issue_1243_a_closed_pane_comes_back_to_its_place() {
    let worker = worker_on("reopen-pane", split_tab());
    wait_until("the split", || {
        in_use(&worker) == Some((TB15.into(), vec!["t1".into(), "t3".into()]))
    });
    worker.send(Command::ClosePane("t1".into()));
    wait_until("one pane", || {
        in_use(&worker) == Some((TB15.into(), vec!["t3".into()]))
    });
    worker.send(Command::Reopen);
    // The mock core gives the new terminal the address that is free, t1.
    wait_until("two panes", || {
        in_use(&worker)
            .is_some_and(|(tab, panes)| tab == TB15 && panes.len() == 2 && panes[1] == "t3")
    });
    assert_eq!(folders(&worker, 0), [json!(API)]);
}

/// The core was set up anew since: its terminals have the old addresses.
#[test]
fn issue_1243_a_tab_closed_on_another_core_stays_closed() {
    let name = "reopen-core";
    let closed = crate::core::closed::Closed {
        core: "wiped".into(),
        space: None,
        tab: TB15.into(),
        name: String::new(),
        index: 0,
        layout: crate::core::store::Saved::default(),
        panes: vec![(terminal_id("t1"), None)],
    };
    crate::core::closed::keep((name, "default"), closed);
    let worker = worker_on(name, split_tab());
    wait_until("two tabs", || ids(&worker) == [TB15, TB16]);
    let before = worker.host.doc().doc();
    worker.send(Command::Reopen);
    wait_until("the reason", || {
        worker.live().status.contains("Nothing closed here")
    });
    assert!(worker.host.doc().runs().is_empty());
    assert_eq!(worker.host.doc().doc(), before);
}

/// Tabs in no document: the same, in the iPad's own list.
#[test]
fn issue_1243_an_ipad_only_tab_and_pane_come_back() {
    let host = Host::default();
    host.set_live(&["t1", "t2"]);
    host.doc().describe("t1", json!({"cwd": API}));
    let worker = worker_on("reopen-local", host);
    worker.send(Command::FocusAddress("t2".into()));
    worker.send(Command::FocusAddress("t1".into()));
    worker.send(Command::SplitInDirection(true));
    wait_until("two panes", || {
        in_use(&worker).is_some_and(|(_, panes)| panes.len() == 2)
    });
    let (tab, panes) = in_use(&worker).unwrap_or_else(|| panic!("tab"));
    let order = ids(&worker);
    let runs = worker.host.doc().runs().len();
    worker.send(Command::ClosePane(panes[0].clone()));
    wait_until("one pane", || {
        in_use(&worker).is_some_and(|(_, now)| now == panes[1..])
    });
    worker.send(Command::Reopen);
    wait_until("the pane back", || {
        in_use(&worker).is_some_and(|(id, now)| id == tab && now.len() == 2 && now[1] == panes[1])
    });
    worker.send(Command::CloseTab(tab.clone()));
    wait_until("the tab gone", || !ids(&worker).contains(&tab));
    worker.send(Command::Reopen);
    wait_until("the tab back", || ids(&worker) == order);
    let shown = tabs(&worker).into_iter().find(|tab| tab.active);
    let shown = shown.unwrap_or_else(|| panic!("no tab in use"));
    assert_eq!(shown.id, tab);
    assert!(shown.vertical, "one above the other");
    assert_eq!(shown.panes.len(), 2);
    assert_eq!(folders(&worker, runs), vec![json!(API); 3]);
}

/// The document cannot be written: nothing starts, and the tab stays kept.
#[test]
fn issue_1243_a_tab_that_cannot_come_back_now_can_later() {
    let worker = worker_on("reopen-later", split_tab());
    worker.send(Command::CloseTab(TB15.into()));
    wait_until("the tab gone", || ids(&worker) == [TB16]);
    let (value, _) = worker.host.doc().doc();
    worker.host.doc().set_external(json!({"spaces": 7}));
    wait_until("an unreadable document", || {
        let rows = worker.session.sessions(worker.live().input_epoch);
        rows.iter().any(|row| {
            let doc = row.doc.as_ref();
            doc.is_some_and(|doc| doc.state == crate::core::DocRows::Unreadable)
        })
    });
    worker.send(Command::Reopen);
    wait_until("the reason", || {
        worker.live().status.contains("Reopen needs it")
    });
    assert!(worker.host.doc().runs().is_empty());
    worker.host.doc().set_external(value);
    std::thread::sleep(Duration::from_millis(500));
    worker.send(Command::Reopen);
    wait_until("the tab back", || ids(&worker).contains(&TB15.to_owned()));
}

#[test]
fn issue_1003_a_tab_moves_in_the_shared_layout_and_in_the_ipads_own() {
    let worker = worker_on("move-shared", split_tab());
    wait_until("two tabs", || ids(&worker) == [TB15, TB16]);
    let step = |id: &str, forward: bool| {
        let id = id.to_owned();
        worker.send(Command::MoveTab(id, forward));
    };
    step(TB15, true);
    wait_until("the first tab last", || ids(&worker) == [TB16, TB15]);
    assert_eq!(in_use(&worker).map(|(id, _)| id).as_deref(), Some(TB15));
    let order = worker.space_tabs(0).into_iter();
    let order = order.map(|tab| tab["id"].clone()).collect::<Vec<_>>();
    assert_eq!(order, [json!(TB16), json!(TB15)], "for every app");
    step(TB15, true);
    wait_until("round the end", || ids(&worker) == [TB15, TB16]);

    let host = Host::default();
    host.set_live(&["t1", "t2"]);
    let worker = worker_on("move-local", host);
    worker.send(Command::FocusAddress("t2".into()));
    worker.send(Command::FocusAddress("t1".into()));
    wait_until("t1 in use", || {
        in_use(&worker).is_some_and(|(_, panes)| panes == ["t1"])
    });
    let order = ids(&worker);
    let tab = in_use(&worker).unwrap_or_else(|| panic!("tab")).0;
    let from = order.iter().position(|id| *id == tab);
    let from = from.unwrap_or_else(|| panic!("{tab} not in {order:?}"));
    let mut expected = order.clone();
    expected.remove(from);
    expected.insert((from + order.len() - 1) % order.len(), tab.clone());
    worker.send(Command::MoveTab(tab.clone(), false));
    wait_until("one place to the left", || ids(&worker) == expected);
    assert_eq!(in_use(&worker).map(|(id, _)| id), Some(tab));
}

//! Reports about the worker in a document space: the folder and command a
//! new terminal gets, the tab drawn after a close, and a terminal of another
//! machine that is in no tab.
use super::*;

const TB16: &str = "tb00000000000000000000000000000016";

/// `two-spaces` with the folders of the report: the drawn space's own, and
/// another space whose terminal is somewhere else.
fn in_folders(focused: &str) -> Host {
    let mut value = fixture("two-spaces");
    value["spaces"][0]["folder"] = json!("/src/webapp");
    value["spaces"][1]["folder"] = json!("/src/api");
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(value);
    host.doc().describe("t1", json!({"cwd": focused}));
    host.doc().describe("t30", json!({"cwd": "/src/api"}));
    host
}

/// New tab, then a split of the new or the old tab: the two folders asked.
fn asked_folders(host: Host) -> Vec<Value> {
    let worker = worker(host);
    worker.send(Command::SplitInDirection(false));
    wait_until("the split's terminal", || {
        worker.host.doc().runs().len() == 1
    });
    worker.send(Command::NewTab);
    wait_until("the new tab's terminal", || {
        worker.host.doc().runs().len() == 2
    });
    let runs = worker.host.doc().runs();
    runs.iter().map(|run| run["cwd"].clone()).collect()
}

/// A new tab and a split start where the pane in use is, else in the
/// space's folder, never where another space's terminal is.
#[test]
fn issue_1232_new_terminals_start_in_the_folder_in_use() {
    let ui = json!("/src/webapp/ui");
    assert_eq!(
        asked_folders(in_folders("/src/webapp/ui")),
        [ui.clone(), ui.clone()]
    );
    let space = json!("/src/webapp");
    assert_eq!(
        asked_folders(in_folders("")),
        [space.clone(), space.clone()]
    );
    // The program in the foreground is where the user is.
    let host = in_folders("/src/webapp");
    host.doc().describe(
        "t1",
        json!({"foreground": {"pid": 7, "name": "zsh", "cwd": "/src/webapp/ui"}}),
    );
    let runs = asked_folders(host);
    assert_eq!(runs[0], ui);
}

/// The folder in use is gone, or on another machine: a terminal starts all
/// the same, where the core's own default is.
#[test]
fn issue_1232_a_folder_that_cannot_be_used_refuses_no_terminal() {
    let host = in_folders("/src/webapp/gone");
    host.doc().lose_folder("/src/webapp/gone");
    each_starts_in_the_default(&host);
    let mut value = fixture("two-spaces");
    value["spaces"][0]["folder"] = json!("/src/webapp");
    value["spaces"][0]["tabs"][0]["root"]["children"][0]["content"]["terminal"] = json!("box/t9");
    let host = Host::default();
    host.set_live(&["box/t9", "t2", "t30"]);
    host.doc().set_silent(value);
    host.doc().describe("box/t9", json!({"cwd": "/on/the/box"}));
    each_starts_in_the_default(&host);
}

/// A new tab and, on another connection, a split of the first tab.
fn each_starts_in_the_default(host: &Host) {
    for (count, command) in [(1, Command::NewTab), (2, Command::SplitInDirection(false))] {
        let worker = worker(host.clone());
        worker.send(command);
        wait_until("the terminal", || host.doc().runs().len() == count);
        assert_eq!(host.doc().runs()[count - 1]["cwd"], Value::Null, "{count}");
    }
}

/// A tab that is in no document follows the same rule.
#[test]
fn issue_1232_an_ipad_only_tab_starts_in_the_folder_in_use() {
    let host = Host::default();
    host.set_live(&["t1"]);
    host.doc().describe("t1", json!({"cwd": "/src/webapp/ui"}));
    let worker = worker(host);
    worker.send(Command::FocusAddress("t1".into()));
    wait_until("t1 in use", || tab_in_use(&worker).as_deref() == Some("t1"));
    let before = worker.host.doc().runs().len();
    worker.send(Command::NewTab);
    wait_until("the new terminal", || {
        worker.host.doc().runs().len() == before + 1
    });
    let runs = worker.host.doc().runs();
    assert_eq!(runs[before]["cwd"], json!("/src/webapp/ui"));
}

/// New tab and split name no program and no environment: herdr-core's own
/// configured shell starts, never a command line of yebisu's.
#[test]
fn issue_1149_new_terminals_leave_the_shell_to_the_core() {
    let worker = worker(seeded("two-spaces"));
    worker.send(Command::NewTab);
    wait_until("the new tab in the document", || {
        worker.space_tabs(0).len() == 3
    });
    worker.send(Command::SplitInDirection(false));
    wait_until("both terminals", || worker.host.doc().runs().len() == 2);
    for run in worker.host.doc().runs() {
        assert_eq!(run["keep"], json!(true), "{run}");
        assert_eq!(run["labels"]["herdr.space"], json!(B1), "{run}");
        assert!(run.get("argv").is_none(), "{run}");
        assert!(run.get("env").is_none(), "{run}");
        assert!(!run.to_string().contains("-ic"), "{run}");
    }
}

/// The session's own row once it is published for the live state.
fn row(worker: &Worker) -> Option<crate::core::SessionInfo> {
    let epoch = worker.live().input_epoch;
    worker
        .session
        .sessions(epoch)
        .into_iter()
        .find(|row| row.name == "default")
}

/// The first terminal of the tab in use.
fn tab_in_use(worker: &Worker) -> Option<String> {
    let tab = row(worker)?.tabs.into_iter().find(|tab| tab.active)?;
    tab.panes.first().cloned()
}

fn drawn_space(worker: &Worker) -> Option<Option<String>> {
    Some(row(worker)?.doc?.selected)
}

/// The terminals attached so far, the last one drawn at the end.
fn attached(worker: &Worker) -> Vec<String> {
    worker.host.doc().attachments()
}

/// Opening an agent of another machine that is in no tab draws it in a tab
/// of the iPad's own; the document is not written.
#[test]
fn issue_1164_a_terminal_of_another_machine_opens_in_its_own_tab() {
    let host = seeded("two-spaces");
    host.set_live(&["t1", "t2", "t30", "box/t9"]);
    let worker = worker(host);
    wait_until("the first space", || {
        drawn_space(&worker) == Some(Some(B1.to_owned()))
    });
    worker.send(Command::FocusAddress("box/t9".into()));
    wait_until("box/t9 drawn", || {
        tab_in_use(&worker).as_deref() == Some("box/t9")
    });
    let shown = row(&worker).unwrap_or_else(|| panic!("row"));
    let tab = shown.tabs.iter().find(|tab| tab.active);
    assert_eq!(
        tab.map(|tab| tab.panes.clone()),
        Some(vec!["box/t9".into()])
    );
    assert_eq!(drawn_space(&worker), Some(None), "iPad-only tabs");
    assert_eq!(attached(&worker).last().map(String::as_str), Some("box/t9"));
    assert!(!worker.live().status.contains("no longer"));
    assert!(worker.host.doc().sets().is_empty());
}

/// Opening a terminal that has ended says so and leaves what is drawn.
#[test]
fn issue_1164_a_terminal_that_ended_leaves_the_drawn_tab() {
    // In no tab, and in a tab of the other space.
    for gone in ["box/t9", "t30"] {
        let host = seeded("two-spaces");
        host.set_live(&["t1", "t2"]);
        host.doc().finish(gone, "exited");
        let worker = worker(host);
        wait_until("the first space", || {
            drawn_space(&worker) == Some(Some(B1.to_owned()))
        });
        worker.send(Command::FocusAddress(gone.into()));
        wait_until("the error", || worker.live().status.contains("no longer"));
        assert_eq!(tab_in_use(&worker).as_deref(), Some("t1"), "{gone}");
        assert_eq!(drawn_space(&worker), Some(Some(B1.to_owned())), "{gone}");
        assert_eq!(attached(&worker), ["t1"], "{gone}");
        // The worker still runs and draws the same space.
        worker.send(Command::SelectTab(TB16.into()));
        wait_until("the second tab", || {
            tab_in_use(&worker).as_deref() == Some("t2")
        });
    }
}

/// In a document space too: a new tab that closes, or whose program ends,
/// goes back to the tab it was opened from, and stays there when the
/// document is read again.
#[test]
fn issue_1536_a_closed_document_tab_shows_the_tab_it_was_opened_from() {
    for by_exit in [false, true] {
        let host = seeded("two-spaces");
        host.set_live(&["t1", "t2", "t30"]);
        let worker = worker(host);
        worker.send(Command::SelectTab(TB16.into()));
        wait_until("the second tab", || {
            tab_in_use(&worker).as_deref() == Some("t2")
        });
        worker.send(Command::NewTab);
        wait_until("the new tab drawn", || {
            row(&worker).is_some_and(|row| row.tabs.len() == 3 && row.tabs[2].active)
        });
        let new = tab_in_use(&worker).unwrap_or_else(|| panic!("new tab"));
        if by_exit {
            worker.host.end(&new, "exited");
        } else {
            let id = row(&worker).map(|row| row.tabs[2].id.clone());
            worker.send(Command::CloseTab(id.unwrap_or_default()));
        }
        wait_until("two tabs", || {
            row(&worker).is_some_and(|row| row.tabs.len() == 2)
        });
        assert_eq!(tab_in_use(&worker).as_deref(), Some("t2"), "exit {by_exit}");
        // The reads that follow (every 200 ms) draw the same tab.
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(tab_in_use(&worker).as_deref(), Some("t2"), "exit {by_exit}");
    }
}

/// A tab that was not just opened: the tab that slides into its place, as
/// before, and not the space's first.
#[test]
fn issue_1536_a_closed_older_document_tab_shows_its_neighbour() {
    let mut value = fixture("two-spaces");
    let mut third = value["spaces"][0]["tabs"][1].clone();
    third["id"] = json!("tbthird");
    third["root"]["id"] = json!("tbthird");
    third["root"]["children"][0]["id"] = json!("pthird");
    third["root"]["children"][0]["content"]["terminal"] = json!("t3");
    if let Some(tabs) = value["spaces"][0]["tabs"].as_array_mut() {
        tabs.push(third);
    }
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3", "t30"]);
    host.doc().set_silent(value);
    let worker = worker(host);
    worker.send(Command::SelectTab(TB16.into()));
    wait_until("the second tab", || {
        tab_in_use(&worker).as_deref() == Some("t2")
    });
    worker.send(Command::CloseTab(TB16.into()));
    wait_until("two tabs", || {
        row(&worker).is_some_and(|row| row.tabs.len() == 2)
    });
    assert_eq!(tab_in_use(&worker).as_deref(), Some("t3"));
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(tab_in_use(&worker).as_deref(), Some("t3"));
}

/// A new iPad-only tab whose program ends before it is drawn: the tab it
/// was opened from stays, not the last one.
#[test]
fn issue_1536_a_new_tab_that_ends_at_once_leaves_its_opener_drawn() {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3"]);
    // The worker's own first tab gets t4, the new tab t5.
    host.doc().end_before_attach("t5");
    let worker = worker(host);
    for terminal in ["t1", "t2", "t1"] {
        worker.send(Command::FocusAddress(terminal.into()));
        wait_until("in use", || {
            tab_in_use(&worker).as_deref() == Some(terminal)
        });
    }
    let (epoch, runs) = (worker.live().input_epoch, worker.host.doc().runs().len());
    worker.send(Command::NewTab);
    wait_until("the new tab came and went", || {
        worker.live().input_epoch > epoch && row(&worker).is_some()
    });
    assert_eq!(worker.host.doc().runs().len(), runs + 1);
    assert_eq!(row(&worker).map(|row| row.tabs.len()), Some(3));
    assert_eq!(tab_in_use(&worker).as_deref(), Some("t1"));
    assert_eq!(attached(&worker).last().map(String::as_str), Some("t1"));
}

//! New tab with more than the host's shell: the terminal's name in the core
//! (herdr-app #1942) and a space that is not the drawn one (#1513).
use super::*;
use crate::core::Start;

const B2: &str = "sp00000000000000000000000000000016";

fn named(name: &str) -> Command {
    Command::Open(Start {
        name: name.into(),
        ..Start::default()
    })
}

/// The drawn space and the ids of its tabs, the one in use marked.
fn drawn(worker: &Worker) -> (Option<String>, Vec<(String, bool)>) {
    let rows = worker.session.sessions(worker.live().input_epoch);
    let row = rows.into_iter().find(|row| row.name == "default");
    let Some(row) = row else {
        return Default::default();
    };
    let tabs = row.tabs.into_iter().map(|tab| (tab.id, tab.active));
    (row.doc.and_then(|doc| doc.selected), tabs.collect())
}

/// In a tab of the shared layout, and in one only the iPad has.
#[test]
fn issue_1942_a_new_tab_can_name_its_terminal() {
    for shared in [true, false] {
        let host = if shared {
            seeded("two-spaces")
        } else {
            Host::default()
        };
        host.doc()
            .describe("t1", json!({"name": "fabraik-job-250"}));
        let worker = worker(host);
        wait_until("the first tab", || !drawn(&worker).1.is_empty());
        let before = worker.host.doc().runs().len();
        let tabs = drawn(&worker).1.len() + 2;
        let run = |count: usize| {
            wait_until("terminal.run", || {
                worker.host.doc().runs().len() == before + count
            });
            worker.host.doc().runs()[before + count - 1].clone()
        };
        worker.send(named("  home-coordinator "));
        assert_eq!(run(1)["name"], json!("home-coordinator"), "{shared}");
        worker.send(Command::NewTab);
        assert!(run(2).get("name").is_none(), "{shared}");
        wait_until("two new tabs", || drawn(&worker).1.len() == tabs);
        worker.send(named("fabraik-job-250"));
        wait_until("the core's error", || {
            worker
                .live()
                .status
                .contains("the name fabraik-job-250 is taken")
        });
        // The reads that follow (every 200 ms) add no tab either.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(drawn(&worker).1.len(), tabs, "{shared}");
        assert_eq!(worker.host.doc().runs().len(), before + 2, "{shared}");
        assert!(worker.live().connected);
    }
}

#[test]
fn issue_1513_a_tab_opens_in_another_space_without_leaving_this_one() {
    let mut value = fixture("two-spaces");
    value["spaces"][1]["folder"] = json!("/src/api");
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(value);
    let worker = worker(host);
    wait_until("the first space", || {
        drawn(&worker).0.as_deref() == Some(B1)
    });
    let before = drawn(&worker);
    let epoch = worker.live().input_epoch;
    worker.send(Command::Open(Start {
        argv: vec!["make".into(), "test".into()],
        space: Some(B2.into()),
        ..Start::default()
    }));
    wait_until("the tab in the second space", || {
        worker.space_tabs(1).len() == 2
    });
    let tab = &worker.space_tabs(1)[1];
    let terminal = &tab["root"]["children"][0]["content"]["terminal"];
    assert_eq!(
        worker.labels_of(terminal),
        json!({"herdr.seen": "0", "herdr.space": B2, "herdr.tab": tab["id"]})
    );
    let run = &worker.host.doc().runs()[0];
    assert_eq!(run["argv"], json!(["make", "test"]));
    assert_eq!(run["cwd"], json!("/src/api"), "that space's own folder");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(worker.space_tabs(0).len(), 2);
    assert_eq!(drawn(&worker), before, "the user stays where they were");
    assert_eq!(worker.live().input_epoch, epoch, "typing goes on");
    // A space that is gone meanwhile starts nothing.
    worker.send(Command::Open(Start {
        space: Some("spgone".into()),
        ..Start::default()
    }));
    wait_until("the reason", || {
        worker.live().status.contains("no longer in the herdr-app")
    });
    assert_eq!(worker.host.doc().runs().len(), 1);
}

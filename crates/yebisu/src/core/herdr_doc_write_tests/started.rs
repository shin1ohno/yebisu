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

#[test]
fn issue_1901_a_new_space_starts_in_the_folder_chosen_for_it() {
    let worker = worker(seeded("two-spaces"));
    worker.send(Command::NewDocSpaceIn(1, "/srv/app".into()));
    wait_until("the third space", || {
        worker.host.doc().doc().0["spaces"]
            .as_array()
            .is_some_and(|spaces| spaces.len() == 3)
    });
    let runs = worker.host.doc().runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["cwd"], json!("/srv/app"));
    let space = &worker.host.doc().doc().0["spaces"][2];
    assert_eq!(space["folder"], json!("/srv/app"));
    assert_eq!(space["name"], json!(""), "named after its folder");
    wait_until("the user is in it", || {
        drawn(&worker).0.as_deref() == space["id"].as_str()
    });
}

/// A new tab, a split and a new space start where the program in the
/// terminal in use is, else where that terminal began.
#[test]
fn issue_1604_a_new_tab_a_split_and_a_space_start_where_the_user_went() {
    let (home, vault) = ("/home/u", "/home/u/Documents/vault");
    for (now, expected) in [(Some(vault), vault), (None, home)] {
        for command in ["tab", "split", "space"] {
            let host = seeded("two-spaces");
            host.doc().describe("t1", json!({"cwd": home}));
            if let Some(cwd) = now {
                let foreground = json!({"pid": 7, "name": "pwsh", "cwd": cwd});
                host.doc().describe("t1", json!({"foreground": foreground}));
            }
            let worker = worker(host);
            wait_until("the first space", || {
                drawn(&worker).0.as_deref() == Some(B1)
            });
            worker.send(match command {
                "tab" => Command::NewTab,
                "split" => Command::SplitInDirection(false),
                _ => Command::NewDocSpace(1),
            });
            wait_until("terminal.run", || worker.host.doc().runs().len() == 1);
            let run = &worker.host.doc().runs()[0];
            assert_eq!(run["cwd"], json!(expected), "{command}");
            if command == "space" {
                let spaces = || worker.host.doc().doc().0["spaces"].clone();
                wait_until("the space", || {
                    spaces().as_array().is_some_and(|all| all.len() == 3)
                });
                assert_eq!(spaces()[2]["folder"], json!(expected));
            }
        }
    }
}

/// A chosen program runs in place of the host's shell; without a choice the
/// core is not told any.
#[test]
fn issue_2000_a_tab_starts_the_shell_chosen_for_it() {
    let worker = worker_on("shell-of-a-tab", seeded("two-spaces"));
    worker.send(Command::Open(Start {
        argv: vec!["/usr/bin/fish".into()],
        ..Start::default()
    }));
    worker.send(Command::NewTab);
    wait_until("both tabs", || worker.space_tabs(0).len() == 4);
    let runs = worker.host.doc().runs();
    assert_eq!(runs[0]["argv"], json!(["/usr/bin/fish"]));
    assert_eq!(runs[0]["labels"]["herdr.space"], json!(B1));
    assert!(runs[1].get("argv").is_none(), "{}", runs[1]);
}

/// The shell chosen for a host starts in its tabs, splits and spaces, and a
/// tab with a program of its own still runs that.
#[test]
fn issue_2000_a_hosts_shell_starts_in_every_new_terminal() {
    let host = "shell-of-a-host";
    let choose = |path: &str| {
        crate::host_shell::choose(host, path).unwrap_or_else(|e| panic!("{e}"));
    };
    choose("/opt/homebrew/bin/fish");
    let worker = worker_on(host, seeded("two-spaces"));
    let run = |command: Command| {
        let before = worker.host.doc().runs().len();
        worker.send(command);
        wait_until("terminal.run", || {
            worker.host.doc().runs().len() == before + 1
        });
        worker.host.doc().runs()[before]["argv"].clone()
    };
    let fish = json!(["/opt/homebrew/bin/fish"]);
    assert_eq!(run(Command::NewTab), fish);
    assert_eq!(run(Command::SplitInDirection(false)), fish);
    assert_eq!(run(Command::NewDocSpace(1)), fish);
    let program = Command::Open(Start {
        argv: vec!["claude".into()],
        ..Start::default()
    });
    assert_eq!(run(program), json!(["claude"]));
    choose("");
    assert_eq!(run(Command::NewTab), Value::Null);
}

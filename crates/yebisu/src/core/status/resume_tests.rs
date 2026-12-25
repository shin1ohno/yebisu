//! Attacks on the memory of agents: a slow or damaged disk, a deleted host,
//! many cores and terminals, and command lines that only look like a session.
use crate::core::{status::StatusMailbox, store};
use sheprd_core_client::wire::Terminal;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const HOST: &str = "mac";

/// `address`, whose own process is `pid`, in `folder`: it runs `argv`.
fn terminal(address: &str, pid: i32, folder: &str, argv: &[&str]) -> Terminal {
    let value = serde_json::json!({
        "address": address, "state": "live", "pid": pid, "argv": ["zsh"], "cwd": folder,
        "foreground": {"pid": pid + 1, "name": argv[0], "argv": argv},
    });
    serde_json::from_value(value).unwrap_or_else(|e| panic!("wire terminal: {e}"))
}

fn root(test: &str) -> PathBuf {
    std::env::temp_dir().join(format!("yebisu-resume-{}-{test}", std::process::id()))
}

fn open(root: &Path, core: &str, stop: &Arc<AtomicBool>) -> StatusMailbox {
    let mailbox = StatusMailbox::default();
    mailbox.remember(Some(root.to_owned()), HOST, core, stop.clone());
    mailbox
}

fn line(mailbox: &StatusMailbox, address: &str) -> Option<String> {
    mailbox.lost_agent(address)?.resume()
}

/// What is offered in `t1` after its host started again.
fn after_restart(argv: &[&str]) -> Option<String> {
    let mailbox = StatusMailbox::default();
    let _ = mailbox.note_now(&[terminal("t1", 100, "/w", argv)]);
    let _ = mailbox.note_now(&[terminal("t1", 200, "/w", &["-zsh"])]);
    line(&mailbox, "t1")
}

const PI: &[&str] = &["pi", "--session", "abc"];

/// The … menu asks for the lost agent while it is drawn: it never waits for
/// the disk that the status thread writes to.
#[test]
fn a_slow_disk_never_holds_the_menu() -> crate::Result<()> {
    let root = root("slow");
    let mailbox = open(&root, "core", &Arc::default());
    let _ = mailbox.note_now(&[terminal("t1", 100, "/w", PI)]);
    let storage = store::LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let writer = mailbox.clone();
    let list = [terminal("t1", 200, "/w", &["-zsh"])];
    let noting = std::thread::spawn(move || drop(writer.note_now(&list)));
    let (sender, answer) = mpsc::channel();
    let reader = mailbox.clone();
    std::thread::spawn(move || {
        let from = Instant::now();
        while line(&reader, "t1").is_none() && from.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = sender.send(line(&reader, "t1"));
    });
    let answered = answer.recv_timeout(Duration::from_secs(5));
    drop(storage);
    assert!(noting.join().is_ok());
    std::fs::remove_dir_all(&root)?;
    assert_eq!(answered.ok().flatten().as_deref(), Some("pi --session abc"));
    Ok(())
}

/// A list that was on its way when the host was deleted writes nothing back.
#[test]
fn a_late_list_never_brings_a_deleted_host_back() -> crate::Result<()> {
    let root = root("deleted");
    let stop = Arc::new(AtomicBool::new(false));
    let mailbox = open(&root, "core", &stop);
    let _ = mailbox.note_now(&[terminal("t1", 100, "/w", PI)]);
    assert_eq!(std::fs::read_dir(&root)?.count(), 1);
    stop.store(true, Ordering::Release);
    store::forget_host(Some(&root), HOST)?;
    let _ = mailbox.note_now(&[terminal("t1", 200, "/w", &["-zsh"])]);
    assert_eq!(std::fs::read_dir(&root)?.count(), 0);
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

/// Every space of a host has a core of its own, and a wiped one a new id:
/// the oldest make room, and the newest is always kept.
#[test]
fn many_cores_never_stop_the_newest_from_being_remembered() -> crate::Result<()> {
    let root = root("cores");
    let folder = format!("/home/u/{}", "x".repeat(400));
    let list = |pid, argv: &[&str]| {
        let name = |n: usize| format!("t{n}");
        let agents = (0..4).map(|n| terminal(&name(n), pid, &folder, argv));
        agents.collect::<Vec<_>>()
    };
    for core in 0..80 {
        let _ = open(&root, &format!("core-{core}"), &Arc::default()).note_now(&list(100, PI));
    }
    let again = open(&root, "core-79", &Arc::default());
    let _ = again.note_now(&list(200, &["-zsh"]));
    let first = open(&root, "core-0", &Arc::default());
    let _ = first.note_now(&list(200, &["-zsh"]));
    std::fs::remove_dir_all(&root)?;
    assert_eq!(line(&again, "t3").as_deref(), Some("pi --session abc"));
    assert_eq!(line(&first, "t3"), None, "the oldest was forgotten");
    Ok(())
}

/// Terminals that are long gone make room for those that run now.
#[test]
fn terminals_that_are_gone_make_room_for_those_that_run() -> crate::Result<()> {
    let root = root("terminals");
    let folder = format!("/home/u/{}", "x".repeat(400));
    let mailbox = open(&root, "core", &Arc::default());
    // `t1…` sorts before every other: the order of names decides nothing.
    let _ = mailbox.note_now(&[terminal("t1", 100, &folder, PI)]);
    for n in 2..600 {
        let now = [
            terminal("t1", 100, &folder, PI),
            terminal(&format!("t{n}"), 100, &folder, PI),
        ];
        let _ = mailbox.note_now(&now);
    }
    let again = open(&root, "core", &Arc::default());
    let back = ["t1", "t599"].map(|t| terminal(t, 200, &folder, &["-zsh"]));
    let _ = again.note_now(&back);
    std::fs::remove_dir_all(&root)?;
    for address in ["t1", "t599"] {
        let offered = line(&again, address);
        assert_eq!(offered.as_deref(), Some("pi --session abc"), "{address}");
    }
    Ok(())
}

#[test]
fn a_damaged_file_offers_nothing_and_is_replaced() -> crate::Result<()> {
    let root = root("damaged");
    let agent = r#"{"kind":"pi","folder":"/w","session":"a;b","pid":100}"#;
    let hostile = format!(r#"{{"core":{{"running":{{"t1":{agent}}}}}}}"#);
    let huge = format!("{{\"x\":\"{}\"}}", "y".repeat(70_000));
    for (bytes, offered) in [
        ("", None),
        ("{\"core\":{\"runn", None),
        ("[]", None),
        (r#"{"core":5}"#, None),
        (r#"{"core":{"running":[1],"lost":"x"}}"#, None),
        (r#"{"core":{"running":{"t1":{"pid":1e99}}}}"#, None),
        (huge.as_str(), None),
        // A session id that a shell would run is not typed from the disk.
        (hostile.as_str(), Some("pi --resume")),
    ] {
        std::fs::create_dir_all(&root)?;
        std::fs::write(store::agents_path(&root, HOST), bytes)?;
        let mailbox = open(&root, "core", &Arc::default());
        let _ = mailbox.note_now(&[terminal("t1", 200, "/w", &["-zsh"])]);
        assert_eq!(line(&mailbox, "t1").as_deref(), offered, "{bytes:.40}");
        let _ = mailbox.note_now(&[terminal("t1", 200, "/w", PI)]);
        let again = open(&root, "core", &Arc::default());
        let _ = again.note_now(&[terminal("t1", 300, "/w", &["-zsh"])]);
        let line = line(&again, "t1");
        assert_eq!(line.as_deref(), Some("pi --session abc"), "{bytes:.40}");
        std::fs::remove_dir_all(&root)?;
    }
    Ok(())
}

/// Two spaces of a host save at once; neither loses the other's agents.
#[test]
fn two_cores_that_save_at_once_keep_both() -> crate::Result<()> {
    let root = root("both");
    let cores = ["core-a", "core-b"];
    std::thread::scope(|scope| {
        for core in cores {
            let mailbox = open(&root, core, &Arc::default());
            scope.spawn(move || {
                for pid in 0..20 {
                    let _ = mailbox.note_now(&[terminal("t1", pid, "/w", PI)]);
                }
            });
        }
    });
    let offered = cores.map(|core| {
        let mailbox = open(&root, core, &Arc::default());
        let _ = mailbox.note_now(&[terminal("t1", 200, "/w", &["-zsh"])]);
        line(&mailbox, "t1")
    });
    std::fs::remove_dir_all(&root)?;
    assert_eq!(offered, cores.map(|_| Some("pi --session abc".to_owned())));
    Ok(())
}

/// Only the agent's own options name its session, and one that it left for a
/// copy is not the one that ran.
#[test]
fn only_the_agents_own_session_is_resumed() {
    let script = "/x/node_modules/@anthropic-ai/claude-code/cli.js";
    for (argv, expected) in [
        (&["node", "-r", "./hook.js", script][..], "claude --resume"),
        (
            &["node", "-r", "./hook.js", script, "-r", "0b7c"],
            "claude --resume 0b7c",
        ),
        (
            &["claude", "--resume", "0b7c", "--fork-session"],
            "claude --resume",
        ),
        (&["codex", "resume", "--last"], "codex resume"),
    ] {
        assert_eq!(after_restart(argv).as_deref(), Some(expected), "{argv:?}");
    }
}

/// An agent keeps its sessions by folder: the line is offered where it
/// finds them, not in the folder that the shell came back in.
#[test]
fn the_line_is_offered_in_the_folder_the_agent_ran_in() {
    let at = |pid, folder: &str, argv: &[&str]| {
        let mut terminal = terminal("t1", pid, "/home/u", argv);
        if let Some(foreground) = &mut terminal.foreground {
            foreground.cwd = folder.to_owned();
        }
        [terminal]
    };
    let mailbox = StatusMailbox::default();
    let _ = mailbox.note_now(&at(100, "/home/u/repo", PI));
    let _ = mailbox.note_now(&at(200, "/home/u", &["-zsh"]));
    assert_eq!(line(&mailbox, "t1"), None);
    let _ = mailbox.note_now(&at(200, "/home/u/repo", &["-zsh"]));
    assert_eq!(line(&mailbox, "t1").as_deref(), Some("pi --session abc"));
}

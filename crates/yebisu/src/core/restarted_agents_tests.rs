//! The offer to start an agent again after the host restarted (issue 99), as
//! the status poll's own lists make it.
use super::*;
use crate::core::status::StatusMailbox;

fn terminal(address: &str, pid: i32, program: &str, cwd: &str, app: Option<&str>) -> Terminal {
    serde_json::from_value(json!({
        "address": address, "state": "live", "keep": true, "pid": pid, "cwd": "/",
        "foreground": {"argv": [program], "name": program, "pid": pid + 1, "cwd": cwd},
        "status": app.map(|app| json!({"app": app, "state": "working", "title": "x"})),
    }))
    .unwrap_or_else(|e| panic!("terminal: {e}"))
}

/// A poll that saw claude in t7 and a shell in t8 before the restart.
fn before() -> StatusMailbox {
    let mailbox = StatusMailbox::default();
    mailbox.watch_agents(Place {
        root: None,
        host: "pro-dev".into(),
        session: "default".into(),
        core: "core".into(),
        stop: Arc::default(),
    });
    mailbox.publish_list(&[
        terminal("t7", 100, "claude", "/w", Some("claude-code")),
        terminal("t8", 101, "zsh", "/w", None),
    ]);
    assert!(mailbox.resume_offers().is_empty());
    mailbox
}

#[test]
fn issue_99_only_the_agents_bare_shell_is_offered_with_its_folder() {
    let mailbox = before();
    let offers = mailbox.resume_offers();
    let shell = |cwd| {
        [
            terminal("t7", 200, "zsh", cwd, None),
            terminal("t8", 201, "zsh", cwd, None),
        ]
    };
    mailbox.publish_list(&shell("/w"));
    let claude = Offer {
        app: "claude".into(),
        folder: "/w".into(),
    };
    assert_eq!(offers.all(), BTreeMap::from([("t7".into(), claude)]));
    assert_eq!(offers.away("t7"), None, "its shell is where claude was");
    // `claude --continue` would open another folder's conversation there.
    mailbox.publish_list(&shell("/elsewhere"));
    assert_eq!(offers.away("t7").as_deref(), Some("/w"));
    mailbox.publish_list(&shell("/w"));
    assert_eq!(offers.away("t7"), None);
}

#[test]
fn issue_99_a_terminal_that_reports_a_status_has_no_offer() {
    let mailbox = before();
    let offers = mailbox.resume_offers();
    // The agent was started again by a script the shell still leads.
    mailbox.publish_list(&[terminal("t7", 200, "zsh", "/w", Some("claude-code"))]);
    assert!(offers.is_empty());
    // It ended before it was seen running: the shell is bare again.
    mailbox.publish_list(&[terminal("t7", 200, "zsh", "/w", None)]);
    let offer = offers.get("t7").and_then(|offer| offer.command());
    assert_eq!(offer, Some(Agent::Claude.command()));
}

#[test]
fn issue_99_the_folder_outlives_the_app_and_a_hostile_one_is_not_kept() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/resume-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let open = || {
        let place = Place {
            root: Some(root.clone()),
            host: "pro-dev".into(),
            session: "default".into(),
            core: "core".into(),
            stop: Arc::default(),
        };
        let offers = Offers::default();
        (Watch::open(place, offers.clone()), offers)
    };
    let long = "/x".repeat(400);
    let mut agents = vec![
        terminal("t1", 100, "claude", "/w", None),
        terminal("t2", 100, "claude", "/w\n\u{1b}]0;evil", None),
        terminal("t3", 100, "claude", &long, None),
    ];
    // Many long folders must not make the file too large to be read again.
    let deep = "/y".repeat(250);
    agents.extend((10..200).map(|n| terminal(&format!("t{n}"), 100, "codex", &deep, None)));
    let (mut watch, _) = open();
    // Another test's store may hold the lock for a moment: lists come again.
    for _ in 0..500 {
        watch.observe(&agents);
        if watch.saved.len() == agents.len() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let (mut watch, offers) = open();
    let shells = agents
        .iter()
        .map(|agent| terminal(&agent.address, 300, "zsh", "/elsewhere", None))
        .collect::<Vec<_>>();
    watch.observe(&shells);
    assert_eq!(
        offers.all().len(),
        agents.len(),
        "the record was unreadable"
    );
    assert_eq!(offers.away("t1").as_deref(), Some("/w"));
    assert_eq!(offers.away("t2"), None);
    assert_eq!(offers.away("t3"), None);
    let _ = std::fs::remove_dir_all(&root);
}

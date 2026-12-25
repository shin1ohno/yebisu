//! Which terminals a host restart left with an agent to continue (issues 288
//! and 1568).
use super::*;
use std::path::Path;

fn terminal(address: &str, program: &[&str], pid: i32) -> Terminal {
    serde_json::from_value(json!({
        "address": address, "state": "live", "pid": pid,
        // What it was started with, which a restart does not change.
        "argv": ["claude"],
        "foreground": {"argv": program, "name": program.first(), "pid": pid + 1},
    }))
    .unwrap_or_else(|e| panic!("terminal: {e}"))
}

fn directory(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/resume-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn place(root: &Path, core: &str) -> Place {
    Place {
        root: Some(root.to_path_buf()),
        host: "pro-dev".into(),
        session: "default".into(),
        core: core.into(),
        stop: Arc::default(),
    }
}

fn open(root: &Path, core: &str) -> (Watch, Offers) {
    let offers = Offers::default();
    (Watch::open(place(root, core), offers.clone()), offers)
}

/// Another test's store may hold the lock for a moment: lists come again.
fn observe(watch: &mut Watch, terminals: &[Terminal]) {
    for _ in 0..500 {
        watch.observe(terminals);
        let kept = watch.seen.iter();
        let kept = kept.map(|(at, seen)| (at.clone(), seen.kept()));
        if watch.saved == kept.collect() {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the record was never written");
}

fn before(root: &Path) {
    let (mut watch, offers) = open(root, "core");
    let list = [
        terminal("t1", &["claude"], 100),
        terminal("t2", &["zsh"], 101),
    ];
    observe(&mut watch, &list);
    assert!(offers.is_empty());
}

fn after() -> [Terminal; 2] {
    [
        terminal("t1", &["-zsh"], 200),
        terminal("t2", &["-zsh"], 201),
    ]
}

#[test]
fn issue_288_a_restart_offers_only_the_terminal_that_ran_an_agent() {
    let root = directory("restart");
    before(&root);
    // The app and the host both started again.
    let (mut watch, offers) = open(&root, "core");
    watch.observe(&after());
    let shown = offers.lock().offers.clone();
    assert_eq!(
        shown,
        BTreeMap::from([("t1".to_owned(), Agent::Claude.into())])
    );
    assert_eq!(Agent::Claude.command(), "claude --continue");
    // It stays until it is answered, over another launch too.
    watch.observe(&after());
    drop(watch);
    let (mut watch, offers) = open(&root, "core");
    watch.observe(&after());
    assert_eq!(offers.take("t1"), Some(Agent::Claude.into()));
    assert_eq!(offers.take("t1"), None, "accepted twice");
    // The shell has not started it yet.
    observe(&mut watch, &after());
    assert!(offers.is_empty());
    let (mut watch, offers) = open(&root, "core");
    watch.observe(&after());
    assert!(offers.is_empty(), "offered again after it was accepted");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn issue_288_no_offer_without_a_restart_or_with_the_agent_running() {
    let root = directory("running");
    for list in [
        // The person ended it: the same process, a shell again.
        [terminal("t1", &["zsh"], 100), terminal("t2", &["zsh"], 101)],
        // Something already started it again.
        [
            terminal("t1", &["/usr/bin/claude"], 200),
            terminal("t2", &["zsh"], 201),
        ],
        [
            terminal("t1", &["node", "/opt/bin/claude"], 200),
            terminal("t2", &["zsh"], 201),
        ],
        // The person does something else in it.
        [terminal("t1", &["vim"], 200), terminal("t2", &["zsh"], 201)],
    ] {
        // Each case from the same record: a running agent renews it.
        before(&root);
        let (mut watch, offers) = open(&root, "core");
        watch.observe(&list);
        assert!(offers.is_empty(), "{list:?}");
    }
    before(&root);
    let (mut watch, offers) = open(&root, "core");
    let mut unknown = after();
    unknown[0].foreground = None;
    watch.observe(&unknown);
    assert!(offers.is_empty(), "no foreground is no shell");
    let (mut other, offers) = open(&root, "another core");
    other.observe(&after());
    assert!(offers.is_empty(), "another core's t1 is another terminal");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn issue_288_an_agent_that_ended_by_itself_is_forgotten_and_a_stopping_host_is_not() {
    let root = directory("ended");
    let (mut watch, offers) = open(&root, "core");
    let running = [terminal("t1", &["codex"], 100)];
    let shell = [terminal("t1", &["zsh"], 100)];
    // The last list of a stopping host: the agent is gone, its shell not yet.
    observe(&mut watch, &running);
    watch.observe(&shell);
    watch.observe(&after());
    assert_eq!(offers.get("t1"), Some(Agent::Codex.into()));
    // Ended for good, and only then the host restarted.
    observe(&mut watch, &running);
    watch.observe(&shell);
    observe(&mut watch, &shell);
    watch.observe(&after());
    assert!(offers.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn issue_288_the_record_holds_no_command_of_the_host() {
    let root = directory("text");
    let (mut watch, offers) = open(&root, "core");
    let hostile = terminal("t1", &["claude", "--resume", "$(evil)"], 100);
    observe(
        &mut watch,
        &[hostile, terminal("t2", &["claude; evil"], 101)],
    );
    let layout = store::load_resume(Some(&root), "pro-dev", "default");
    let layout = layout.unwrap_or_else(|| panic!("no record"));
    assert!(!layout.to_string().contains("evil"), "{layout}");
    watch.observe(&after());
    let offer = offers.get("t1").and_then(|offer| offer.command());
    assert_eq!(offer, Some("claude --continue"));
    // A changed file names no command either.
    let mut forged = layout;
    forged["terminals"]["t2"] = json!({"agent": "rm -rf", "pid": 1});
    store::save_resume(Some(&root), "pro-dev", "default", &forged)
        .unwrap_or_else(|e| panic!("{e}"));
    let (mut watch, offers) = open(&root, "core");
    watch.observe(&after());
    assert_eq!(offers.get("t2"), None);
    // Deleting the host forgets it.
    store::forget_host(Some(&root), "pro-dev").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(store::load_resume(Some(&root), "pro-dev", "default"), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn issue_288_an_offer_ends_when_no_list_confirms_the_shell() {
    let root = directory("stale");
    before(&root);
    let (mut watch, offers) = open(&root, "core");
    watch.observe(&after());
    let now = Instant::now();
    assert_eq!(offers.at("t1", now), Some(Agent::Claude.into()));
    // The lists hang: what runs there by now is not known.
    assert_eq!(offers.at("t1", now + FRESH), None);
    // The next list brings it back, or shows what else runs.
    watch.observe(&after());
    assert_eq!(offers.get("t1"), Some(Agent::Claude.into()));
    watch.observe(&[terminal("t1", &["vim"], 200)]);
    assert_eq!(offers.get("t1"), None);
    let _ = std::fs::remove_dir_all(&root);
}

/// A listed terminal running `app` (a bare shell for "") as process `pid`, on
/// a core that names no foreground.
fn listed(address: &str, app: &str, pid: i32, extra: Value) -> Value {
    let mut terminal = json!({"address": address, "state": "live", "argv": ["zsh"],
        "cwd": "/w/app", "pid": pid});
    if !app.is_empty() {
        terminal["status"] = json!({"app": app, "state": "working", "title": ""});
    }
    if let (Some(terminal), Some(extra)) = (terminal.as_object_mut(), extra.as_object()) {
        terminal.extend(extra.clone());
    }
    terminal
}

fn restarted(address: &str, pid: i32) -> Value {
    listed(address, "", pid, json!({"reason": "stopped_by_restart"}))
}

fn terminals(list: Value) -> Vec<Terminal> {
    serde_json::from_value(list).unwrap_or_else(|e| panic!("terminals: {e}"))
}

#[test]
fn issue_1568_an_agent_a_restart_ended_is_offered_again() {
    let root = directory("reported");
    let (mut watch, offers) = open(&root, "core");
    let running = |t6: &str| {
        terminals(json!([
            listed("t1", "claude-code", 100, json!({})),
            listed("t2", "", 101, json!({})),
            listed(
                "t3",
                "claude",
                102,
                json!({"foreground": {"pid": 9, "name": "claude",
                "cwd": "/w/my it"}})
            ),
            listed("t4", "goose", 103, json!({})),
            listed("t5", "codex", 104, json!({})),
            listed("t6", t6, 105, json!({})),
            listed("t7", "claude", 106, json!({})),
        ]))
    };
    observe(&mut watch, &running("claude"));
    assert_eq!(offers.get("t1"), None, "it runs");
    // The user ends t6's agent; the host then restarts, and the app too.
    watch.observe(&running(""));
    observe(&mut watch, &running(""));
    drop(watch);
    let (mut watch, offers) = open(&root, "core");
    let list = terminals(json!([
        restarted("t1", 200),
        restarted("t2", 201),
        restarted("t3", 202),
        restarted("t4", 203),
        // The user started something there meanwhile.
        listed(
            "t5",
            "",
            204,
            json!({"reason": "stopped_by_restart",
            "foreground": {"pid": 9, "name": "vim", "argv": ["vim"]}})
        ),
        restarted("t6", 205),
        // Another process, but no restart of the host.
        listed(
            "t7",
            "",
            206,
            json!({"reason": "exited", "foreground": {"pid": 9, "name": "zsh"}})
        ),
    ]));
    watch.observe(&list);
    let command = |address: &str| offers.get(address).map(|offer| offer.command());
    let offer = offers.get("t1").unwrap_or_else(|| panic!("no offer"));
    assert_eq!(
        (offer.app.as_str(), offer.folder.as_str()),
        ("claude", "/w/app")
    );
    assert_eq!(offer.command(), Some("claude --continue"));
    assert_eq!(offers.away("t1"), None, "its shell is where claude was");
    // Its new shell is in /w/app: Resume names the folder and types nothing.
    assert_eq!(command("t3"), Some(Some("claude --continue")));
    assert_eq!(offers.away("t3").as_deref(), Some("/w/my it"));
    assert_eq!(command("t4"), Some(None), "no command is known: text only");
    for none in ["t2", "t5", "t6", "t7"] {
        assert_eq!(offers.get(none), None, "{none}");
    }
    // It stays until it is used, and does not come back after.
    watch.observe(&list);
    assert!(offers.take("t1").is_some());
    watch.observe(&list);
    assert_eq!(offers.get("t1"), None);
    let _ = std::fs::remove_dir_all(&root);
}

/// The host names the folder: whatever it is, it is shown and never typed.
/// Without it the command could continue another folder's conversation, so an
/// offer in another folder says so (`away`).
#[test]
fn issue_1568_a_folder_is_named_and_never_typed() {
    let root = directory("folder");
    let (mut watch, offers) = open(&root, "core");
    for folder in [
        "/w/app",
        "/w/日本語 メモ",
        r"C:\src\app",
        r"/w/x\'; touch owned #",
        "/w/x\u{2019}; touch owned; \u{2019}",
        "/w/$(touch owned)",
        "/w/`touch owned`",
        "/w/%PATH%",
        "/w/hidden\u{202e}txt",
    ] {
        let run = |app: &str, pid: i32, cwd: &str| {
            terminals(json!([listed("t1", app, pid, json!({"cwd": cwd}))]))
        };
        observe(&mut watch, &run("claude", 100, folder));
        let shell = |cwd: &str| {
            let extra = json!({"cwd": cwd, "reason": "stopped_by_restart"});
            terminals(json!([listed("t1", "", 200, extra)]))
        };
        watch.observe(&shell(folder));
        assert_eq!(offers.away("t1"), None, "{folder}");
        watch.observe(&shell("/home/me"));
        let offer = offers.get("t1").unwrap_or_else(|| panic!("{folder}"));
        assert_eq!(offer.command(), Some("claude --continue"), "{folder}");
        assert_eq!(offer.folder, folder);
        assert_eq!(offers.away("t1").as_deref(), Some(folder));
    }
    let _ = std::fs::remove_dir_all(&root);
}

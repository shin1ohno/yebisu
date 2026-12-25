//! Which terminals a host restart left with an agent to continue (issue 288).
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
        let kept = kept.map(|(at, seen)| (at.clone(), (seen.agent, seen.pid)));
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
    assert_eq!(shown, BTreeMap::from([("t1".to_owned(), Agent::Claude)]));
    assert_eq!(Agent::Claude.command(), "claude --continue");
    // It stays until it is answered, over another launch too.
    watch.observe(&after());
    drop(watch);
    let (mut watch, offers) = open(&root, "core");
    watch.observe(&after());
    assert_eq!(offers.take("t1"), Some(Agent::Claude));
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
    assert_eq!(offers.get("t1"), Some(Agent::Codex));
    // Ended for good, and only then the host restarted.
    observe(&mut watch, &running);
    watch.observe(&shell);
    observe(&mut watch, &shell);
    watch.observe(&after());
    assert!(offers.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn issue_288_the_record_holds_no_text_of_the_host() {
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
    assert_eq!(
        offers.get("t1").map(Agent::command),
        Some("claude --continue")
    );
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
    assert_eq!(offers.at("t1", now), Some(Agent::Claude));
    // The lists hang: what runs there by now is not known.
    assert_eq!(offers.at("t1", now + FRESH), None);
    // The next list brings it back, or shows what else runs.
    watch.observe(&after());
    assert_eq!(offers.get("t1"), Some(Agent::Claude));
    watch.observe(&[terminal("t1", &["vim"], 200)]);
    assert_eq!(offers.get("t1"), None);
    let _ = std::fs::remove_dir_all(&root);
}

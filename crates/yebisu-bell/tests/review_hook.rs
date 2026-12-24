//! What a review of the hook client and the listener found. A test marked
//! `finding` fails today and describes what should happen instead. Run them
//! with: cargo test -p yebisu-bell --test review_hook -- --ignored

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Daemon, Hook, State, agent::Agent, fake, question};
use serde_json::{Value, json};
use std::{
    io::{Read as _, Write as _},
    os::unix::{
        fs::PermissionsExt as _,
        net::{UnixListener, UnixStream},
        process::CommandExt as _,
    },
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell::{
    clock::SystemClock,
    source::{
        Channel, HandOff, SourceEvent,
        claude::{Context, HOOK_TIMEOUT_S, Listener, Subagents},
    },
};
use yebisu_bell_core::desk::HandOver;

fn report(state: &State, input: &Value) {
    Hook::start(state.path(), input).finish().assert_silent();
}

/// A process of this test that ends with it.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// tests/hook_client.rs calls this message garbage. It is refused there only
/// when the socket closes before the hook has said that it is about to print,
/// so that test fails now and then: 8 of 25 runs on the reviewer's machine.
#[test]
#[ignore = "finding: a list is taken for an order, which makes garbage_is_never_printed fail at random"]
fn a_list_is_not_an_order() {
    let state = State::new();
    let listener = UnixListener::bind(state.socket()).unwrap();
    std::fs::set_permissions(state.socket(), std::fs::Permissions::from_mode(0o600)).unwrap();
    let hook = Hook::start(state.path(), &question("ls"));
    let (mut stream, _) = listener.accept().unwrap();
    let decision = json!({"hookSpecificOutput": {
        "hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}});
    let order = json!(["write", decision.to_string()]).to_string();
    let length = u32::try_from(order.len()).unwrap();
    stream.write_all(&length.to_be_bytes()).unwrap();
    stream.write_all(order.as_bytes()).unwrap();
    hook.finish().assert_silent();
}

/// The owner can have other hooks that decide. The record names no program, but
/// it says what was decided.
#[test]
#[ignore = "finding: a refusal is Applied although the record says that a hook allowed the call"]
fn a_decision_of_another_hook_is_not_this_answer() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let hook = agent.asks(state.path(), "t1", "rm a");
    assert_eq!(daemon.line(), "asked 1 once rm a");
    daemon.tell("answer 1 c2");
    assert!(!hook.finish().stdout.is_empty());
    agent.takes("t1", "allow");
    let settled = daemon.line_within(Duration::from_secs(8));
    assert_eq!(settled, "settled 1 true Ok(Lost)");
}

/// The same where only the order tells two equal calls apart.
#[test]
#[ignore = "finding: a refusal claims the permission that an equal question got"]
fn an_equal_question_cannot_lend_its_opposite_decision() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.calls("t1", "ls");
    agent.calls("t2", "ls");
    let ask = agent.event("PermissionRequest", "ls");
    let _one = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 1 once ls");
    let two = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 2 once ls");
    daemon.tell("answer 2 c2");
    assert!(!two.finish().stdout.is_empty());
    agent.takes("t1", "allow");
    agent.ends_by("t2", "user_temporary");
    let settled = daemon.line_within(Duration::from_secs(8));
    assert_ne!(settled, "settled 2 true Ok(Applied)");
}

/// "Yes" at the terminal came first, and its command runs for a while. The name
/// of whoever decided follows only when it ends.
#[test]
#[ignore = "finding: an answer that lost to the terminal's yes is Applied when the command runs longer than 0.4 s"]
fn a_started_call_does_not_say_who_started_it() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.says("waiting");
    let hook = agent.asks(state.path(), "t1", "sleep 1");
    assert_eq!(daemon.line(), "asked 1 once sleep 1");
    daemon.tell("answer 1 c1");
    assert!(!hook.finish().stdout.is_empty());
    agent.starts("t1");
    agent.says("busy");
    std::thread::sleep(Duration::from_secs(1));
    agent.ends_by("t1", "user_temporary");
    assert_eq!(daemon.line(), "settled 1 true Ok(Lost)");
}

/// Nothing at all is heard of the agent after the answer was printed.
#[test]
#[ignore = "finding: the answer to a subagent's question is Applied without any sign from the agent"]
fn silence_after_a_subagents_answer_proves_nothing() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start_with(state.path(), "SUBAGENTS", "always");
    let mut input = agent.event("PermissionRequest", "rm a");
    input["agent_id"] = json!("a1b2");
    let hook = agent.hook(state.path(), &input);
    assert_eq!(daemon.line(), "asked 1 once rm a");
    daemon.tell("answer 1 c1");
    assert!(!hook.finish().stdout.is_empty());
    let settled = daemon.line_within(Duration::from_secs(8));
    assert_eq!(settled, "settled 1 true Ok(Unknown)");
}

/// Two programs report in the order in which the system lets them run. With
/// Claude Code 2.1.358 the second of two equal calls asked 23 to 123 ms after
/// the hook that reports the first one had connected.
#[test]
#[ignore = "finding: the late report of a finished call closes the next question about an equal one"]
fn a_late_report_of_the_last_call_leaves_the_next_question_open() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.says("waiting");
    let first = agent.asks(state.path(), "t1", "cargo test");
    assert_eq!(daemon.line(), "asked 1 once cargo test");
    daemon.tell("answer 1 c1");
    assert!(!first.finish().stdout.is_empty());
    agent.starts("t1");
    agent.says("busy");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
    assert_eq!(daemon.line(), "resumed 1");
    agent.takes("t1", "allow");
    agent.ends_by("t1", "hook");

    agent.says("waiting");
    let mut second = agent.asks(state.path(), "t2", "cargo test");
    assert_eq!(daemon.line(), "asked 2 once cargo test");
    // The agent's own event names the call.
    let mut ran = agent.event("PostToolUse", "cargo test");
    ran["tool_use_id"] = json!("t1");
    report(&state, &ran);
    daemon.quiet_for(Duration::from_millis(700));
    assert!(second.is_running());
}

/// The dialog of the main session is drawn beside its hook, so waiting for a
/// slow listener would cost nothing.
#[test]
#[ignore = "finding: a listener that is stalled for more than a second never shows the question"]
fn a_question_survives_a_listener_that_was_stalled() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    daemon.signal("STOP");
    let _hook = agent.asks(state.path(), "t1", "ls");
    std::thread::sleep(Duration::from_millis(1_500));
    daemon.signal("CONT");
    // The dialog is still open at the terminal.
    assert!(daemon.line().starts_with("asked 1 "));
}

/// Nothing reports the end of an agent that was killed, and a question without
/// a waiting hook has no process that would notice it. Until it expires after a
/// day, it stays on the devices and keeps its claim on the terminal.
#[test]
#[ignore = "finding: a question for the terminal outlives its killed agent"]
fn a_question_for_the_terminal_ends_with_its_agent() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    // It asks, its hook is let go at once, and it stays at its dialog.
    let script = r#"CLAUDE_PID=$$ "$0" hook claude --state "$1"; exec sleep 60"#;
    let mut agent = Process(
        Command::new("sh")
            .env_clear()
            .args(["-c", script])
            .arg(hook_support::program())
            .arg(state.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let input = question("terminal rm a").to_string();
    let mut stdin = agent.0.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    assert_eq!(daemon.line(), "asked 1 terminal terminal rm a");
    daemon.quiet_for(Duration::from_millis(500));
    agent.0.kill().unwrap();
    agent.0.wait().unwrap();
    let ended = daemon.line_within(Duration::from_secs(10));
    assert_eq!(ended, "ended 1 Withdrawn");
}

/// What a client on macOS sends: it cannot read its agent's arguments, so the
/// listener asks `ps`, which joins them with spaces.
fn ask_like_a_mac(state: &State, agent: &Process) -> UnixStream {
    let hello = json!({
        "v": 1, "event": "PermissionRequest", "payload": question("ls"),
        "env": {"CLAUDE_CODE_ENTRYPOINT": "cli"}, "pid": 1, "started": null,
        "parents": [{"pid": agent.0.id(), "started": null, "name": "", "print": null}],
    })
    .to_string();
    let mut stream = UnixStream::connect(state.socket()).unwrap();
    let length = u32::try_from(hello.len()).unwrap();
    stream.write_all(&length.to_be_bytes()).unwrap();
    stream.write_all(hello.as_bytes()).unwrap();
    stream
}

fn agent_started_with(arguments: &[&str]) -> Process {
    let mut command = Command::new("sh");
    command
        .arg0("claude")
        .args(["-c", "sleep 60; :"])
        .args(arguments);
    Process(command.spawn().unwrap())
}

#[test]
#[ignore = "finding: on macOS a first prompt that mentions -p hides every question of the session"]
fn a_prompt_is_not_an_argument() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let agent = agent_started_with(&["run mkdir -p out and then the tests"]);
    let _client = ask_like_a_mac(&state, &agent);
    assert_eq!(daemon.line(), "asked 1 once ls");
}

#[test]
fn an_ordinary_agent_without_known_arguments_is_asked_about() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let agent = agent_started_with(&["run the tests"]);
    let mut client = ask_like_a_mac(&state, &agent);
    assert_eq!(daemon.line(), "asked 1 once ls");
    let mut order = [0; 4];
    client.read_exact(&mut order).unwrap();
    assert_ne!(u32::from_be_bytes(order), 0);
}

/// Of two equal questions the one that a device answered has run. The report
/// must not close the other one, whose dialog is open.
#[test]
fn the_report_of_an_equal_call_belongs_to_the_answered_question() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let mut open = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    let answered = agent.asks(state.path(), "t2", "ls");
    assert_eq!(daemon.line(), "asked 2 once ls");
    daemon.tell("answer 2 c1");
    assert!(!answered.finish().stdout.is_empty());
    agent.takes("t2", "allow");
    assert_eq!(daemon.line(), "settled 2 true Ok(Applied)");
    report(&state, &agent.event("PostToolUse", "ls"));
    assert_eq!(daemon.line(), "resumed 2");
    daemon.quiet_for(Duration::from_millis(500));
    assert!(open.is_running());
}

/// The next question, which must be one that a device can answer.
async fn channel(events: &mut mpsc::Receiver<SourceEvent>) -> oneshot::Sender<HandOff> {
    loop {
        match events.recv().await.unwrap() {
            SourceEvent::Asked {
                channel: Channel::Once(channel),
                lifetime_ms,
                ..
            } => {
                // It may not outlive the process that waits for the answer.
                assert!(lifetime_ms < HOOK_TIMEOUT_S * 1_000);
                return channel;
            }
            SourceEvent::Folder { .. } => {}
            other => panic!("unexpected: {other:?}"),
        }
    }
}

/// Two equal questions are answered at the same moment, and the agent takes one
/// decision of a hook. That one may count only once.
#[tokio::test(flavor = "multi_thread")]
async fn one_decision_does_not_prove_two_answers() {
    let (state, agent) = (State::new(), Agent::new());
    let (sender, mut events) = mpsc::channel(16);
    let listener = Listener::bind(state.path()).await.unwrap();
    let serving = tokio::spawn(listener.serve(Context {
        events: sender,
        clock: SystemClock::shared(),
        adapter: Arc::new(fake::Fake),
        locate: Arc::new(|_| Box::pin(async { None })),
        subagents: Subagents::Never,
        lifetime_ms: u64::MAX,
    }));
    agent.calls("t1", "ls");
    agent.calls("t2", "ls");
    let ask = agent.event("PermissionRequest", "ls");
    let one = agent.hook(state.path(), &ask);
    let first = channel(&mut events).await;
    let two = agent.hook(state.path(), &ask);
    let second = channel(&mut events).await;

    let (answer, first_done) = fake::hand_off("c1");
    first.send(answer).unwrap();
    let (answer, second_done) = fake::hand_off("c1");
    second.send(answer).unwrap();
    for hook in [one, two] {
        let left = tokio::task::spawn_blocking(move || hook.finish()).await;
        assert!(!left.unwrap().stdout.is_empty());
    }
    agent.takes("t1", "allow");
    agent.ends_by("t2", "user_temporary");
    let results = [first_done.await.unwrap(), second_done.await.unwrap()];
    let applied = |result: &&HandOver| **result == HandOver::Applied;
    assert_eq!(results.iter().filter(applied).count(), 1, "{results:?}");
    serving.abort();
}

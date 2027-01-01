//! What the origin is told: how an answer ended, and which question a report or
//! a silence is about.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Daemon, Hook, State, agent::Agent, event, framed, hello, question};
use serde_json::{Value, json};
use std::{
    io::{Read as _, Write as _},
    os::unix::{net::UnixStream, process::CommandExt as _},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn report(state: &State, input: &Value) {
    Hook::start(state.path(), input).finish().assert_silent();
}

fn with(mut input: Value, name: &str, value: &str) -> Value {
    input[name] = json!(value);
    input
}

/// A process of this test that ends with it.
struct Process(Child);

impl Process {
    fn start(command: &mut Command) -> Self {
        Self(command.spawn().unwrap())
    }

    fn kill(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn send(state: &State, bytes: &[u8]) -> UnixStream {
    let mut stream = UnixStream::connect(state.socket()).unwrap();
    stream.write_all(bytes).unwrap();
    stream
}

/// Only the dialog of a long call goes away, which can be somebody else's
/// doing. The origin waits five seconds and must have heard by then what is
/// known. What a record of the start changes is in `hook_started.rs`.
#[test]
fn a_long_call_without_a_record_of_its_start_is_unknown() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.says("waiting");
    let hook = agent.asks(state.path(), "t1", "sleep 600");
    assert_eq!(daemon.line(), "asked 1 once sleep 600");
    let answered = Instant::now();
    daemon.tell("answer 1 c1");
    assert!(!hook.finish().stdout.is_empty());
    agent.says("busy");
    assert_eq!(daemon.line(), "settled 1 true Ok(Unknown)");
    let after = answered.elapsed();
    assert!(after < Duration::from_secs(5), "{after:?}");
    assert_eq!(daemon.line(), "resumed 1");
}

/// The device was removed between its accepted answer and the agent.
#[test]
fn a_device_removed_before_the_hook_prints_is_not_heard() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let hook = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("answer 1 removed:c1");
    assert_eq!(daemon.line(), "settled 1 true Ok(Unknown)");
    hook.finish().assert_silent();
}

/// Another hook of the owner allowed the equal call before the device answered.
#[test]
fn an_earlier_decision_proves_no_later_answer() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.calls("t1", "ls");
    agent.calls("t2", "ls");
    let ask = agent.event("PermissionRequest", "ls");
    let one = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 1 once ls");
    let two = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 2 once ls");
    agent.takes("t1", "allow");
    // Too early for anybody to be sure which question that was about.
    daemon.quiet_for(Duration::from_millis(300));
    daemon.tell("answer 2 c1");
    assert!(!two.finish().stdout.is_empty());
    agent.ends_by("t2", "user_temporary");
    let mut results = [daemon.line(), daemon.line()];
    results.sort();
    let expected = ["ended 1 AnsweredAtTerminal", "settled 2 true Ok(Lost)"];
    assert_eq!(results, expected);
    one.finish().assert_silent();
}

/// Its dialog was drawn as well, so a key can have let the call run.
#[test]
fn a_report_does_not_say_who_let_the_call_run() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let hook = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("answer 1 c1");
    assert!(!hook.finish().stdout.is_empty());
    report(&state, &agent.event("PostToolUse", "ls"));
    assert_eq!(daemon.line(), "settled 1 true Ok(Unknown)");
    assert_eq!(daemon.line(), "resumed 1");
}

#[test]
fn a_silent_agent_did_not_resume() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.says("waiting");
    let hook = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("answer 1 c1");
    assert!(!hook.finish().stdout.is_empty());
    assert_eq!(daemon.line(), "settled 1 true Ok(Unknown)");
    // The dialog is still open. That it closes later is somebody else's doing.
    agent.says("busy");
    daemon.quiet_for(Duration::from_millis(600));
}

/// Another hook of the owner allowed what the device allowed, or refused it.
#[test]
fn only_the_same_decision_counts() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let cases = [
        ("c1", "allow", "Applied"),
        ("c1", "deny", "Lost"),
        ("c2", "deny", "Applied"),
        ("c2", "allow", "Lost"),
        // With an answer inside.
        ("long:3", "allow", "Applied"),
        ("long:3", "deny", "Lost"),
    ];
    for (number, (choice, decided, result)) in cases.into_iter().enumerate() {
        let number = number + 1;
        let id = format!("t{number}");
        let hook = agent.asks(state.path(), &id, &id);
        assert_eq!(daemon.line(), format!("asked {number} once {id}"));
        daemon.tell(&format!("answer {number} {choice}"));
        assert!(!hook.finish().stdout.is_empty());
        agent.takes(&id, decided);
        assert_eq!(daemon.line(), format!("settled {number} true Ok({result})"));
        report(&state, &agent.event("Stop", ""));
        if result == "Applied" {
            assert_eq!(daemon.line(), format!("resumed {number}"));
        }
    }
}

#[test]
fn a_report_ends_the_question_of_the_call_it_names() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    let mut one = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    // Long enough for the transcript to tell the two apart.
    daemon.quiet_for(Duration::from_millis(1_500));
    let two = agent.asks(state.path(), "t2", "ls");
    assert_eq!(daemon.line(), "asked 2 once ls");
    daemon.quiet_for(Duration::from_millis(1_500));
    // Not the older one, and nobody's when the call is unheard of.
    let ran = |id| with(agent.event("PostToolUse", "ls"), "tool_use_id", id);
    report(&state, &ran("t0"));
    report(&state, &ran("t2"));
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
    two.finish().assert_silent();
    daemon.quiet_for(Duration::from_millis(400));
    assert!(one.is_running());
}

/// Two equal questions are open, and the key at the terminal was for the second.
#[test]
fn a_started_call_ends_its_own_question_only() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    let mut one = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    // Long enough for the transcript to say which call is the first one's.
    daemon.quiet_for(Duration::from_millis(1_500));
    let two = agent.asks(state.path(), "t2", "ls");
    assert_eq!(daemon.line(), "asked 2 once ls");
    agent.starts("t2");
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
    two.finish().assert_silent();
    daemon.quiet_for(Duration::from_millis(400));
    assert!(one.is_running());
}

/// The hook is often faster than the line about its call. Until that is there,
/// an equal call in the transcript can be another question's.
#[test]
fn an_earlier_equal_call_does_not_end_a_new_question() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    let one = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    let ask = agent.event("PermissionRequest", "ls");
    let mut two = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 2 once ls");
    agent.starts("t1");
    daemon.quiet_for(Duration::from_millis(400));
    agent.calls("t2", "ls");
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    report(
        &state,
        &with(agent.event("PostToolUse", "ls"), "tool_use_id", "t1"),
    );
    one.finish().assert_silent();
    daemon.quiet_for(Duration::from_millis(400));
    assert!(two.is_running());
}

/// The first question ended before anybody could be sure which call it was. The
/// report of the second one, which is just like it, must not be taken for its.
#[test]
fn a_report_is_not_given_to_an_equal_question_that_is_over() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    let one = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    one.signal("KILL");
    assert_eq!(daemon.line(), "ended 1 Withdrawn");
    agent.refuses("t1");
    let two = agent.asks(state.path(), "t2", "ls");
    assert_eq!(daemon.line(), "asked 2 once ls");
    let ran = with(agent.event("PostToolUse", "ls"), "tool_use_id", "t2");
    report(&state, &ran);
    let soon = Duration::from_millis(500);
    assert_eq!(daemon.line_within(soon), "ended 2 AnsweredAtTerminal");
    two.finish().assert_silent();
}

/// Two equal calls wait side by side, and a device allows the second one. Its
/// report must not end the first, whose dialog is still open.
#[test]
fn a_report_goes_to_the_answered_one_of_two_equal_questions() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let mut one = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    let two = agent.asks(state.path(), "t2", "ls");
    assert_eq!(daemon.line(), "asked 2 once ls");
    // Long enough for a look at both, too short to be sure of either.
    daemon.quiet_for(Duration::from_millis(400));
    daemon.tell("answer 2 c1");
    assert!(!two.finish().stdout.is_empty());
    agent.starts("t2");
    agent.takes("t2", "allow");
    let ran = with(agent.event("PostToolUse", "ls"), "tool_use_id", "t2");
    report(&state, &ran);
    assert_eq!(daemon.line(), "settled 2 true Ok(Applied)");
    assert!(one.is_running());
}

/// Nobody has answered yet, and somebody at the terminal allows one of the two.
#[test]
fn a_report_ends_the_right_one_of_two_equal_questions() {
    for ran_first in [true, false] {
        let (state, agent) = (State::new(), Agent::new());
        let daemon = Daemon::start(state.path());
        let one = agent.asks(state.path(), "t1", "ls");
        assert_eq!(daemon.line(), "asked 1 once ls");
        let two = agent.asks(state.path(), "t2", "ls");
        assert_eq!(daemon.line(), "asked 2 once ls");
        let ran = if ran_first { "t1" } else { "t2" };
        let ran = with(agent.event("PostToolUse", "ls"), "tool_use_id", ran);
        report(&state, &ran);
        let (number, ended, mut open) = if ran_first {
            (1, one, two)
        } else {
            (2, two, one)
        };
        let line = format!("ended {number} AnsweredAtTerminal");
        assert_eq!(daemon.line_within(Duration::from_millis(500)), line);
        ended.finish().assert_silent();
        daemon.quiet_for(Duration::from_millis(1_200));
        assert!(open.is_running());
    }
}

/// Reports name calls that no transcript has explained.
#[test]
fn a_late_report_finds_its_question_without_the_transcript() {
    let state = State::new();
    let mut daemon = Daemon::start(state.path());
    let _one = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 1 once ls");
    // The origin has closed it, and somebody answers at the terminal.
    daemon.tell("drop 1");
    assert_eq!(daemon.line(), "dropped 1 true");
    let two = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 2 once ls");
    let ran = |id| with(event("PostToolUse", "ls"), "tool_use_id", id);
    report(&state, &ran("t1"));
    daemon.quiet_for(Duration::from_millis(300));
    report(&state, &ran("t2"));
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
    two.finish().assert_silent();

    // What is over with its turn takes nothing from the next one.
    let three = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 3 once ls");
    let four = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 4 once ls");
    report(&state, &event("Stop", ""));
    let mut ended = [daemon.line(), daemon.line()];
    ended.sort();
    let expected = ["ended 3 AnsweredAtTerminal", "ended 4 AnsweredAtTerminal"];
    assert_eq!(ended, expected);
    for hook in [three, four] {
        hook.finish().assert_silent();
    }
    let _five = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 5 once ls");
    report(&state, &ran("t5"));
    assert_eq!(daemon.line(), "ended 5 AnsweredAtTerminal");
}

/// A refused call never runs, so the next report is about another one.
#[test]
fn a_refused_question_takes_no_report() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let one = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("answer 1 c2");
    assert!(!one.finish().stdout.is_empty());
    agent.takes("t1", "deny");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
    let two = agent.asks(state.path(), "t2", "ls");
    assert_eq!(daemon.line(), "asked 2 once ls");
    report(&state, &agent.event("PostToolUse", "ls"));
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
    two.finish().assert_silent();
}

#[test]
fn the_late_end_of_a_turn_is_not_the_end_of_the_next_one() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let ask = with(question("ls"), "prompt_id", "p2");
    let mut hook = Hook::start(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 1 once ls");
    for name in ["Stop", "Interrupt"] {
        report(&state, &with(event(name, ""), "prompt_id", "p1"));
    }
    report(&state, &with(event("PostToolUse", "ls"), "prompt_id", "p1"));
    daemon.quiet_for(Duration::from_millis(400));
    assert!(hook.is_running());
    report(&state, &with(event("Interrupt", ""), "prompt_id", "p2"));
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    hook.finish().assert_silent();
}

/// The listener had no time, and the hook has given up on it.
#[test]
fn a_question_whose_hook_has_gone_is_for_the_terminal() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    let env = json!({"CLAUDE_CODE_ENTRYPOINT": "cli"});
    let asks = |command: &str| {
        let input = agent.event("PermissionRequest", command);
        framed(&hello(&input, &env, std::process::id()))
    };
    agent.calls("t1", "one");
    daemon.signal("STOP");
    drop(send(&state, &asks("one")));
    // The agent has stopped this hook: nobody is being asked any more.
    agent.calls("t2", "two");
    let left = framed(&json!({"did": "left", "why": "stopped"}));
    drop(send(&state, &[asks("two"), left].concat()));
    // This one was answered at the terminal in the meantime.
    agent.calls("t3", "three");
    agent.starts("t3");
    drop(send(&state, &asks("three")));
    daemon.signal("CONT");
    let asked = daemon.line();
    assert!(asked.starts_with("asked "), "{asked}");
    assert!(asked.ends_with(" terminal one"), "{asked}");
    daemon.quiet_for(Duration::from_millis(700));
    agent.starts("t1");
    assert!(daemon.line().ends_with(" AnsweredAtTerminal"));
}

/// Neither the number of a dead process that nobody has collected yet, nor a
/// system without `/proc`, keeps a question alive.
#[test]
fn a_question_ends_with_its_agent() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let mut agent = Process::start(Command::new("sleep").arg("60"));
    let env = json!({"CLAUDE_CODE_ENTRYPOINT": "cli"});
    let from_here = hello(&question("terminal a"), &env, agent.0.id());
    // A hook in a container of its own, where processes have other numbers.
    let mut from_elsewhere = hello(&question("terminal b"), &env, agent.0.id());
    from_elsewhere["pid"] = json!(1);
    let _one = send(&state, &framed(&from_here));
    assert_eq!(daemon.line(), "asked 1 terminal terminal a");
    let _two = send(&state, &framed(&from_elsewhere));
    assert_eq!(daemon.line(), "asked 2 terminal terminal b");
    daemon.quiet_for(Duration::from_millis(700));
    agent.kill();
    if cfg!(target_os = "linux") {
        assert_eq!(daemon.line(), "ended 1 Withdrawn");
    } else {
        // No containers of this kind there, so the agent's number is believed
        // and both end at the same look, in no particular order.
        let mut ended = [daemon.line(), daemon.line()];
        ended.sort();
        assert_eq!(ended, ["ended 1 Withdrawn", "ended 2 Withdrawn"]);
    }
    daemon.quiet_for(Duration::from_millis(700));

    if cfg!(target_os = "linux") {
        let script = r#"CLAUDE_PID=$$ "$0" hook claude --state "$1"; exec sleep 60"#;
        let mut command = Command::new("sh");
        command
            .env_clear()
            .args(["-c", script])
            .arg(hook_support::program())
            .arg(state.path())
            .stdin(Stdio::piped());
        let mut agent = Process::start(&mut command);
        let mut stdin = agent.0.stdin.take().unwrap();
        let input = question("terminal c").to_string();
        stdin.write_all(input.as_bytes()).unwrap();
        drop(stdin);
        assert_eq!(daemon.line(), "asked 3 terminal terminal c");
        daemon.quiet_for(Duration::from_millis(500));
        agent.0.kill().unwrap();
        assert_eq!(daemon.line(), "ended 3 Withdrawn");
    }
}

/// Where only `ps` shows the arguments. What the agent says of itself counts
/// more, because an option's value can look like `-p` there.
#[test]
fn a_run_without_a_dialog_is_recognised_from_its_options() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let (silent, cli) = (json!({}), json!({"CLAUDE_CODE_ENTRYPOINT": "cli"}));
    let cases: [(&[&str], &Value, bool); 8] = [
        (&["-p", "do it"], &silent, false),
        (&["--model", "opus", "--print", "do it"], &silent, false),
        (&["--verbose", "-c", "-p"], &silent, false),
        (&["run mkdir -p out"], &silent, true),
        (&["--model", "opus", "run mkdir -p out"], &silent, true),
        (&["--", "-p"], &silent, true),
        (&["--system-prompt", "use -p always"], &silent, false),
        (&["--system-prompt", "use -p always"], &cli, true),
    ];
    let mut asked = 0;
    for (arguments, env, asks) in cases {
        let mut command = Command::new(hook_support::program());
        command.env("PLAYS_AGENT", "1").arg0("claude");
        let agent = Process::start(command.args(arguments));
        let asking = hello(&question("ls"), env, agent.0.id());
        let mut client = send(&state, &framed(&asking));
        if asks {
            asked += 1;
            assert_eq!(daemon.line(), format!("asked {asked} once ls"));
            drop(client);
            assert_eq!(daemon.line(), format!("ended {asked} Withdrawn"));
        } else {
            let mut rest = Vec::new();
            client.read_to_end(&mut rest).unwrap();
            assert!(rest.is_empty());
            daemon.quiet_for(Duration::from_millis(50));
        }
    }
}

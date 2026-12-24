//! Hook processes against the real listener in a process of its own: what the
//! origin hears, what the agent reads, and that a late answer goes nowhere.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Daemon, Hook, Left, State, agent::Agent, question};
use serde_json::{Value, json};
use std::{
    io::{Read as _, Write as _},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

/// An event that is only reported.
fn report(state: &State, input: &Value) {
    Hook::start(state.path(), input).finish().assert_silent();
}

fn decision(left: &Left) -> Value {
    assert_eq!(left.code, Some(0), "{left:?}");
    assert!(left.stderr.is_empty(), "{left:?}");
    assert!(left.stdout.ends_with(b"}\n"), "{left:?}");
    let output: Value = serde_json::from_slice(&left.stdout).unwrap();
    assert_eq!(
        output["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
    output["hookSpecificOutput"]["decision"].clone()
}

#[test]
fn an_answer_reaches_the_process_that_asked() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let first = agent.asks(state.path(), "t1", "ls one");
    assert_eq!(daemon.line(), "asked 1 once ls one");
    let second = agent.asks(state.path(), "t2", "ls two");
    assert_eq!(daemon.line(), "asked 2 once ls two");

    daemon.tell("answer 2 c2");
    let denied = decision(&second.finish());
    assert_eq!(denied, json!({"behavior": "deny", "message": "いいえ"}));
    // Printed is not taken: only the agent's own word settles it.
    daemon.quiet_for(Duration::from_millis(500));
    agent.takes("t2", "deny");
    assert_eq!(daemon.line(), "settled 2 true Ok(Applied)");

    daemon.tell("answer 1 c1");
    assert_eq!(decision(&first.finish()), json!({"behavior": "allow"}));
    // That the call starts shows two things at once.
    agent.starts("t1");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
    assert_eq!(daemon.line(), "resumed 1");

    // The end of the turn shows that a refused agent went on.
    report(&state, &agent.event("Stop", ""));
    assert_eq!(daemon.line(), "resumed 2");
    daemon.quiet_for(Duration::from_millis(300));
}

#[test]
fn an_answer_that_the_terminal_beat_is_lost() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    // What the agent did with a printed answer, and what follows from it.
    type Did = fn(&Agent, &State, &str);
    let cases: [(&str, Did, &str); 8] = [
        ("c2", |agent, _, id| agent.starts(id), "Lost"),
        (
            "c2",
            |agent, _, id| agent.ends_by(id, "user_temporary"),
            "Lost",
        ),
        (
            "c1",
            |agent, _, id| agent.ends_by(id, "user_reject"),
            "Lost",
        ),
        ("c1", |agent, _, id| agent.ends_by(id, "hook"), "Applied"),
        ("c1", |agent, _, id| agent.refuses(id), "Lost"),
        ("c2", |agent, _, id| agent.refuses(id), "Lost"),
        // Without a transcript the end of the call has to do.
        (
            "c2",
            |agent, state, id| report(state, &agent.event("PostToolUse", id)),
            "Lost",
        ),
        ("c1", |_, _, _| {}, "Unknown"),
    ];
    for (number, (choice, did, result)) in cases.into_iter().enumerate() {
        let number = number + 1;
        let id = format!("t{number}");
        let hook = agent.asks(state.path(), &id, &id);
        assert_eq!(daemon.line(), format!("asked {number} once {id}"));
        daemon.tell(&format!("answer {number} {choice}"));
        assert!(!hook.finish().stdout.is_empty());
        did(&agent, &state, &id);
        let settled = daemon.line_within(Duration::from_secs(8));
        assert_eq!(settled, format!("settled {number} true Ok({result})"));
        if result == "Applied" {
            report(&state, &agent.event("Stop", ""));
            assert_eq!(daemon.line(), format!("resumed {number}"));
        }
    }
}

#[test]
fn an_answer_with_content_needs_the_hooks_name() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let hook = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("answer 1 long:3");
    assert!(!hook.finish().stdout.is_empty());
    // That the call went on does not show with which content.
    agent.starts("t1");
    report(&state, &agent.event("PostToolUse", "ls"));
    daemon.quiet_for(Duration::from_millis(600));
    agent.takes("t1", "allow");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
}

#[test]
fn equal_questions_each_need_a_decision_of_their_own() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    // Settled long ago: it must not be taken for one of the new ones.
    agent.calls("t0", "ls");
    agent.takes("t0", "allow");
    agent.calls("t1", "ls");
    let one = agent.asks(state.path(), "t2", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    let two = agent.hook(state.path(), &agent.event("PermissionRequest", "ls"));
    assert_eq!(daemon.line(), "asked 2 once ls");
    daemon.tell("answer 1 c1");
    assert!(!one.finish().stdout.is_empty());
    agent.takes("t2", "allow");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
    // The second answer is printed, but the agent takes no second decision.
    daemon.tell("answer 2 c2");
    assert!(!two.finish().stdout.is_empty());
    agent.ends_by("t1", "user_temporary");
    let settled = daemon.line_within(Duration::from_secs(8));
    assert_eq!(settled, "settled 2 true Ok(Unknown)");
}

#[test]
fn the_terminal_can_be_faster() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let ask = |command: &str, number: u32| {
        let hook = agent.hook(state.path(), &agent.event("PermissionRequest", command));
        assert_eq!(daemon.line(), format!("asked {number} once {command}"));
        hook
    };
    let one = ask("one", 1);
    let mut two = ask("two", 2);
    let mut same = ask("two", 3);

    // What proves nothing about these questions leaves them open.
    report(&state, &agent.event("PostToolUse", "other"));
    report(&state, &agent.event("UserPromptSubmit", ""));
    let mut other_session = agent.event("Stop", "");
    other_session["session_id"] = json!("99999999-0000-0000-0000-000000000000");
    report(&state, &other_session);
    for name in ["PostToolUse", "SubagentStop"] {
        let mut subagent = agent.event(name, "one");
        subagent["agent_id"] = json!("a1b2");
        report(&state, &subagent);
    }
    daemon.quiet_for(Duration::from_millis(300));

    report(&state, &agent.event("PostToolUse", "one"));
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    one.finish().assert_silent();
    // A device's answer now finds nothing to answer.
    daemon.tell("answer 1 c1");
    assert_eq!(daemon.line(), "dropped 1 false");

    // Two equal calls: each report ends one of them, the older one first.
    report(&state, &agent.event("PostToolUseFailure", "two"));
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
    assert!(same.is_running());
    report(&state, &agent.event("Stop", ""));
    assert_eq!(daemon.line(), "ended 3 AnsweredAtTerminal");
    finish_silently(&mut two);
    finish_silently(&mut same);
}

/// Waits for the end of a hook that is still borrowed.
fn finish_silently(hook: &mut Hook) {
    let end = Instant::now() + Duration::from_secs(5);
    while hook.is_running() {
        assert!(Instant::now() < end, "the hook did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut output = Vec::new();
    let stdout = hook.child.stdout.as_mut().unwrap();
    stdout.read_to_end(&mut output).unwrap();
    assert!(output.is_empty());
}

#[test]
fn a_hook_that_the_agent_stops_ends_its_question() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    for (number, (signal, how)) in [("TERM", "AnsweredAtTerminal"), ("KILL", "Withdrawn")]
        .into_iter()
        .enumerate()
    {
        let number = number + 1;
        let mut hook = Hook::start(state.path(), &question("ls"));
        assert_eq!(daemon.line(), format!("asked {number} once ls"));
        hook.signal(signal);
        assert_eq!(daemon.line(), format!("ended {number} {how}"));
        finish_silently(&mut hook);
    }
    let hook = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 3 once ls");
    report(&state, &hook_support::event("SessionEnd", ""));
    assert_eq!(daemon.line(), "ended 3 Withdrawn");
    hook.finish().assert_silent();
}

#[test]
fn a_yes_at_the_terminal_is_seen_before_the_command_ends() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    // It has not said "waiting" yet: that must not end the question.
    agent.says("busy");
    let by_status = agent.asks(state.path(), "t1", "sleep 600");
    assert_eq!(daemon.line(), "asked 1 once sleep 600");
    daemon.quiet_for(Duration::from_millis(700));
    agent.says("waiting");
    daemon.quiet_for(Duration::from_millis(700));
    agent.says("busy");
    let pressed = Instant::now();
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    println!("closed {:?} after the status changed", pressed.elapsed());
    assert!(pressed.elapsed() < Duration::from_secs(2));
    by_status.finish().assert_silent();

    // Another dialog keeps the session waiting; the transcript still tells.
    agent.says("waiting");
    let by_transcript = agent.asks(state.path(), "t2", "sleep 700");
    assert_eq!(daemon.line(), "asked 2 once sleep 700");
    let mut other = agent.asks(state.path(), "t3", "sleep 800");
    assert_eq!(daemon.line(), "asked 3 once sleep 800");
    daemon.quiet_for(Duration::from_millis(300));
    agent.starts("t2");
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
    by_transcript.finish().assert_silent();
    assert!(other.is_running());
}

#[test]
fn an_answer_that_crosses_the_terminals_is_not_handed_over() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    // The next look at these files is up to 250 ms away; the answer comes at once.
    type Pressed = fn(&Agent);
    let pressed: [Pressed; 3] = [
        |agent| agent.says("busy"),
        |agent| agent.starts("t2"),
        |agent| agent.refuses("t3"),
    ];
    for (number, pressed) in pressed.into_iter().enumerate() {
        let number = number + 1;
        agent.says("waiting");
        let id = format!("t{number}");
        let hook = agent.asks(state.path(), &id, &id);
        assert_eq!(daemon.line(), format!("asked {number} once {id}"));
        daemon.quiet_for(Duration::from_millis(400));
        pressed(&agent);
        daemon.tell(&format!("answer {number} c1"));
        assert_eq!(daemon.line(), format!("settled {number} true Ok(Lost)"));
        hook.finish().assert_silent();
    }
}

#[test]
fn an_answered_agent_is_seen_working_at_once() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.says("waiting");
    let hook = agent.asks(state.path(), "t1", "sleep 600");
    assert_eq!(daemon.line(), "asked 1 once sleep 600");
    daemon.tell("answer 1 c1");
    assert!(!hook.finish().stdout.is_empty());
    // This call leaves no record of its start, but no dialog is left either.
    agent.says("busy");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
    assert_eq!(daemon.line(), "resumed 1");
}

#[test]
fn questions_that_no_hook_may_hold() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    // A subagent's dialog appears only after its hook has ended, and nobody
    // can tell whether somebody waits for it at a terminal that is none.
    let mut subagent = agent.event("PermissionRequest", "rm a");
    subagent["agent_id"] = json!("a1b2");
    let left = agent.hook(state.path(), &subagent).finish();
    left.assert_silent();
    assert!(left.after < Duration::from_millis(900), "{:?}", left.after);
    assert_eq!(daemon.line(), "asked 1 terminal rm a");
    report(&state, &agent.event("Stop", ""));
    daemon.quiet_for(Duration::from_millis(200));
    let mut done = agent.event("PostToolUse", "rm a");
    done["agent_id"] = json!("a1b2");
    report(&state, &done);
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");

    // The adapter knows no safe answer.
    let hook = Hook::start(state.path(), &question("terminal only"));
    hook.finish().assert_silent();
    assert_eq!(daemon.line(), "asked 2 terminal terminal only");

    // `claude -p` has no dialog: nobody is being asked.
    let mut command = Hook::command(state.path());
    command.env("CLAUDE_CODE_ENTRYPOINT", "sdk-cli");
    Hook::start_with(command, question("rm c").to_string().as_bytes())
        .finish()
        .assert_silent();
    // Not a question that the adapter understands.
    let strange = json!({"hook_event_name": "PermissionRequest", "session_id": "s"});
    Hook::start(state.path(), &strange).finish().assert_silent();
    daemon.quiet_for(Duration::from_millis(300));
}

#[test]
fn a_dying_listener_releases_everyone_and_the_next_one_starts_clean() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let hooks: Vec<Hook> = (1..=5)
        .map(|number| {
            let hook = Hook::start(state.path(), &question("ls"));
            assert_eq!(daemon.line(), format!("asked {number} once ls"));
            hook
        })
        .collect();
    daemon.kill();
    for hook in hooks {
        hook.finish().assert_silent();
    }
    let daemon = Daemon::start(state.path());
    let _hook = Hook::start(state.path(), &question("again"));
    assert_eq!(daemon.line(), "asked 1 once again");
}

#[test]
fn the_origin_can_close_a_question() {
    let state = State::new();
    let mut daemon = Daemon::start(state.path());
    let hook = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("drop 1");
    assert_eq!(daemon.line(), "dropped 1 true");
    hook.finish().assert_silent();
    // The origin knows already.
    daemon.quiet_for(Duration::from_millis(300));
}

#[test]
fn an_answer_that_cannot_be_expressed_is_not_guessed() {
    let state = State::new();
    let mut daemon = Daemon::start(state.path());
    let hook = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("answer 1 nonsense");
    assert_eq!(daemon.line(), "settled 1 true Ok(Unknown)");
    hook.finish().assert_silent();
}

#[test]
fn a_long_answer_arrives_whole() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let hook = agent.asks(state.path(), "t1", "ls");
    assert_eq!(daemon.line(), "asked 1 once ls");
    // Far more than a pipe holds; the reader below starts late.
    daemon.tell("answer 1 long:3000000");
    std::thread::sleep(Duration::from_millis(300));
    let left = hook.finish();
    agent.takes("t1", "allow");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
    let answer: Value = serde_json::from_slice(&left.stdout).unwrap();
    let echo = &answer["hookSpecificOutput"]["decision"]["updatedInput"]["command"];
    assert_eq!(echo.as_str().unwrap().len(), 3_000_000);
}

/// A hook that sleeps through its answer must not wake up and give it.
#[test]
fn an_answer_nobody_confirmed_is_unknown_and_is_never_given_later() {
    let state = State::new();
    let mut daemon = Daemon::start(state.path());
    let hook = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 1 once ls");
    hook.signal("STOP");
    daemon.tell("answer 1 c1");
    daemon.quiet_for(Duration::from_secs(4));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(daemon.line(), "settled 1 true Ok(Unknown)");
    hook.signal("CONT");
    hook.finish().assert_silent();
}

#[test]
fn nonsense_from_a_client_does_no_harm() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let frame = |text: &str| {
        let length = u32::try_from(text.len()).unwrap().to_be_bytes();
        [&length[..], text.as_bytes()].concat()
    };
    let hello = |v: u8| {
        json!({"v": v, "event": "PermissionRequest", "payload": question("x"),
               "env": {}, "pid": 1, "started": null, "parents": []})
        .to_string()
    };
    for bytes in [
        b"".to_vec(),
        vec![0xff; 100],
        vec![0; 100],
        frame("{}"),
        frame("null"),
        frame(&hello(2)),
        frame(&hello(1).replace(hook_support::SESSION, &"s".repeat(1_000))),
        frame(&"[".repeat(100_000)),
        frame(&hello(1))[..50].to_vec(),
    ] {
        let mut stream = UnixStream::connect(state.socket()).unwrap();
        let _ = stream.write_all(&bytes);
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut answer = Vec::new();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let _ = stream.read_to_end(&mut answer);
        assert!(answer.is_empty());
    }
    daemon.quiet_for(Duration::from_millis(200));
    let _hook = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 1 once ls");
}

#[test]
fn a_question_is_named_after_its_terminal_until_it_is_over() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start_with(state.path(), "SHOW_AGENT", "1");
    let session = "Some(Session(\"11111111-2222-3333-4444-555555555555\"))";
    for (number, (variables, expected)) in [
        (&[][..], session),
        (&[("HERDR_PANE_ID", "w1:p1")], "w1:p1"),
        (&[("HC_TERMINAL_ID", "t7")], "t7"),
        // It was started from that pane, but does not run there.
        (
            &[("HERDR_PANE_ID", "w1:p1"), ("CLAUDE_JOB_DIR", "/x")],
            session,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let number = number + 1;
        let mut command = agent.command(state.path());
        command.envs(variables.iter().copied());
        let input = agent.event("PermissionRequest", "ls").to_string();
        let hook = Hook::start_with(command, input.as_bytes());
        let named = daemon.line();
        assert!(named.contains(expected), "{named}");
        assert_eq!(daemon.line(), format!("asked {number} once ls"));
        assert_eq!(daemon.line(), format!("folder {number} /tmp"));
        daemon.quiet_for(Duration::from_millis(100));
        daemon.tell(&format!("drop {number}"));
        let mut told = vec![daemon.line()];
        if expected != session {
            told.push(daemon.line());
            assert!(told.iter().any(|line| line.starts_with("given up:")));
        }
        assert!(told.contains(&format!("dropped {number} true")), "{told:?}");
        hook.finish().assert_silent();
    }
}

#[test]
fn only_one_listener_can_run() {
    let state = State::new();
    let daemon = Daemon::start(state.path());
    let second = std::process::Command::new(hook_support::program())
        .arg("listen")
        .arg(state.path())
        .stderr(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!second.status.success());
    // The first one still has its socket.
    let _hook = Hook::start(state.path(), &question("ls"));
    assert_eq!(daemon.line(), "asked 1 once ls");
}

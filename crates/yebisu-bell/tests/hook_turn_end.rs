//! Turns that end with a question to the person: when it is shown, and what
//! ends it. Nothing here may wait for an answer.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Daemon, Hook, State, agent::Agent};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The session has ended a turn that began with the person's message `prompt`.
fn stop(agent: &Agent, prompt: &str, message: &str) -> Value {
    json!({
        "hook_event_name": "Stop", "session_id": agent.session, "prompt_id": prompt,
        "transcript_path": agent.transcript(), "cwd": "/work/place",
        "permission_mode": "default", "stop_hook_active": false,
        "last_assistant_message": message, "background_tasks": [], "session_crons": [],
    })
}

fn event(agent: &Agent, name: &str, prompt: &str) -> Value {
    json!({"hook_event_name": name, "session_id": agent.session, "prompt_id": prompt,
           "prompt": "secret words", "cwd": "/work/place"})
}

fn tell(agent: &Agent, state: &State, input: &Value) {
    let before = Instant::now();
    agent.hook(state.path(), input).finish().assert_silent();
    let took = before.elapsed();
    assert!(took < Duration::from_secs(1), "the agent waited {took:?}");
}

/// A session that has asked something at the end of its turn, and rests.
fn asked(question: &str) -> (State, Agent, Daemon) {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    agent.says("idle");
    tell(&agent, &state, &stop(&agent, "p1", question));
    assert_eq!(daemon.line(), format!("asked 1 terminal {question}"));
    (state, agent, daemon)
}

#[test]
fn a_question_at_the_end_of_a_turn_is_shown_and_the_next_message_ends_it() {
    let (state, agent, daemon) = asked("Which one?");
    // The report of the message that began this turn can be late.
    tell(&agent, &state, &event(&agent, "UserPromptSubmit", "p1"));
    daemon.quiet_for(Duration::from_millis(800));
    tell(&agent, &state, &event(&agent, "UserPromptSubmit", "p2"));
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    daemon.quiet_for(Duration::from_millis(400));
}

#[test]
fn everything_that_goes_on_ends_it() {
    // The next turn has ended before anybody looked.
    let (state, agent, daemon) = asked("Which one?");
    tell(&agent, &state, &stop(&agent, "p2", "Done."));
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    // It is replaced by the question of a later turn.
    tell(&agent, &state, &stop(&agent, "p3", "And now?"));
    assert_eq!(daemon.line(), "asked 2 terminal And now?");
    tell(&agent, &state, &stop(&agent, "p4", "And then?"));
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
    assert_eq!(daemon.line(), "asked 3 terminal And then?");
    // Something in the background woke it.
    agent.says("busy");
    assert_eq!(daemon.line(), "ended 3 AnsweredAtTerminal");
    agent.says("idle");
    // It asks about a call.
    tell(&agent, &state, &stop(&agent, "p5", "Ready?"));
    assert_eq!(daemon.line(), "asked 4 terminal Ready?");
    let hook = agent.asks(state.path(), "t1", "ls");
    let mut lines = [daemon.line(), daemon.line()];
    lines.sort();
    assert_eq!(lines, ["asked 5 once ls", "ended 4 AnsweredAtTerminal"]);
    // `/clear` and the end of the session.
    drop(hook);
    assert!(daemon.line().starts_with("ended 5 "));
    tell(&agent, &state, &stop(&agent, "p7", "Shall I?"));
    assert_eq!(daemon.line(), "asked 6 terminal Shall I?");
    tell(&agent, &state, &event(&agent, "SessionEnd", "p7"));
    assert_eq!(daemon.line(), "ended 6 Withdrawn");
}

#[test]
fn a_subagent_does_not_ask_and_does_not_end_it() {
    let (state, agent, daemon) = asked("Which one?");
    let mut other = stop(&agent, "p9", "Which file?");
    other["agent_id"] = json!("a1");
    tell(&agent, &state, &other);
    other["hook_event_name"] = json!("SubagentStop");
    tell(&agent, &state, &other);
    // Nor does another session.
    let mut elsewhere = event(&agent, "UserPromptSubmit", "p2");
    elsewhere["session_id"] = json!("99999999-2222-3333-4444-555555555555");
    tell(&agent, &state, &elsewhere);
    daemon.quiet_for(Duration::from_millis(1_000));
}

/// A message typed while the agent worked begins the next turn at once.
#[test]
fn a_session_that_goes_on_at_once_asks_nothing() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    agent.says("busy");
    tell(&agent, &state, &stop(&agent, "p1", "Which one?"));
    daemon.quiet_for(Duration::from_millis(1_900));
    // It rested for a moment only.
    agent.says("idle");
    tell(&agent, &state, &stop(&agent, "p2", "Which one?"));
    std::thread::sleep(Duration::from_millis(100));
    agent.says("busy");
    daemon.quiet_for(Duration::from_millis(800));
    // It comes to rest a moment after its hook has started.
    tell(&agent, &state, &stop(&agent, "p3", "Which one?"));
    std::thread::sleep(Duration::from_millis(200));
    agent.says("idle");
    assert_eq!(daemon.line(), "asked 3 terminal Which one?");
}

#[test]
fn only_a_session_with_somebody_at_its_terminal_asks() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    let input = stop(&agent, "p1", "Which one?").to_string();
    for (name, value) in [
        ("CLAUDE_CODE_ENTRYPOINT", "sdk-cli"),
        ("CLAUDE_JOB_DIR", "/jobs/1"),
    ] {
        let mut command = agent.command(state.path());
        command.env(name, value);
        Hook::start_with(command, input.as_bytes())
            .finish()
            .assert_silent();
    }
    daemon.quiet_for(Duration::from_millis(900));
}

#[test]
fn a_statement_asks_nothing() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    tell(&agent, &state, &stop(&agent, "p1", "Done."));
    daemon.quiet_for(Duration::from_millis(900));
}

/// Without the listener the hook leaves at once and says nothing.
#[test]
fn nothing_happens_without_the_program() {
    let (state, agent) = (State::new(), Agent::new());
    tell(&agent, &state, &stop(&agent, "p1", "Which one?"));
}

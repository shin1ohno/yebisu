//! Allowed calls that run for longer than anybody waits: the origin hears soon
//! that the call has begun, and who had allowed it when the call has ended.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Daemon, Hook, State, agent::Agent};
use std::time::{Duration, Instant};

/// Asks about a call, waits until the transcript is sure to have it, and lets a
/// device give `choice`.
fn answered(agent: &Agent, state: &State, daemon: &mut Daemon, choice: &str) {
    agent.says("waiting");
    let hook = agent.asks(state.path(), "t1", "sleep 600");
    assert_eq!(daemon.line(), "asked 1 once sleep 600");
    daemon.quiet_for(Duration::from_millis(1_100));
    daemon.tell(&format!("answer 1 {choice}"));
    assert!(!hook.finish().stdout.is_empty());
}

#[test]
fn the_device_hears_within_a_second_or_so_that_a_long_call_has_begun() {
    for (source, proof) in [("hook", "Applied"), ("user_temporary", "Lost")] {
        let (state, agent) = (State::new(), Agent::new());
        let mut daemon = Daemon::start(state.path());
        answered(&agent, &state, &mut daemon, "c1");
        let since = Instant::now();
        agent.starts("t1");
        agent.says("busy");
        assert_eq!(daemon.line(), "settled 1 true Ok(Started)");
        let after = since.elapsed();
        assert!(after < Duration::from_millis(1_600), "{after:?}");
        assert_eq!(daemon.line(), "resumed 1");
        // Nothing more is known while it runs.
        daemon.quiet_for(Duration::from_millis(500));
        agent.ends_by("t1", source);
        Hook::start(state.path(), &agent.event("PostToolUse", "sleep 600"))
            .finish()
            .assert_silent();
        assert_eq!(daemon.line(), format!("proved 1 {proof}"));
        daemon.quiet_for(Duration::from_millis(300));
    }
}

/// The report of the end can get lost.
#[test]
fn a_proof_is_found_without_a_report() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    answered(&agent, &state, &mut daemon, "c1");
    agent.starts("t1");
    assert_eq!(daemon.line(), "settled 1 true Ok(Started)");
    assert_eq!(daemon.line(), "resumed 1");
    agent.ends_by("t1", "hook");
    assert_eq!(daemon.line(), "proved 1 Applied");
}

#[test]
fn a_call_that_ends_soon_is_applied_at_once() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    answered(&agent, &state, &mut daemon, "c1");
    agent.starts("t1");
    std::thread::sleep(Duration::from_millis(200));
    agent.takes("t1", "allow");
    assert_eq!(daemon.line(), "settled 1 true Ok(Applied)");
    assert_eq!(daemon.line(), "resumed 1");
    daemon.quiet_for(Duration::from_millis(500));
}

/// That it runs does not show which answer it runs with.
#[test]
fn a_call_with_an_answer_inside_is_never_only_started() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    answered(&agent, &state, &mut daemon, "long:3");
    agent.starts("t1");
    assert_eq!(daemon.line(), "settled 1 true Ok(Unknown)");
    assert_eq!(daemon.line(), "resumed 1");
}

#[test]
fn a_refused_call_that_starts_was_somebody_elses_doing() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    answered(&agent, &state, &mut daemon, "c2");
    agent.starts("t1");
    assert_eq!(daemon.line(), "settled 1 true Ok(Lost)");
}

/// Two equal calls wait. The start of one says nothing about the other.
#[test]
fn the_start_of_an_equal_call_is_no_sign() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    agent.calls("t1", "ls");
    agent.calls("t2", "ls");
    let ask = agent.event("PermissionRequest", "ls");
    let one = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 1 once ls");
    let two = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 2 once ls");
    daemon.quiet_for(Duration::from_millis(1_100));
    daemon.tell("answer 2 c1");
    assert!(!two.finish().stdout.is_empty());
    agent.starts("t1");
    daemon.quiet_for(Duration::from_millis(1_500));
    agent.starts("t2");
    let mut results = [daemon.line(), daemon.line()];
    results.sort();
    let expected = ["ended 1 AnsweredAtTerminal", "settled 2 true Ok(Started)"];
    assert_eq!(results, expected);
    one.finish().assert_silent();
}

/// Two equal calls ask at nearly the same moment, and a key at the terminal lets
/// one of them run for long. Its card goes away; the other one can be answered.
#[test]
fn the_start_of_one_of_two_equal_calls_ends_one_question() {
    for first in [true, false] {
        let (state, agent) = (State::new(), Agent::new());
        let mut daemon = Daemon::start(state.path());
        let one = agent.asks(state.path(), "t1", "ls");
        assert_eq!(daemon.line(), "asked 1 once ls");
        let two = agent.asks(state.path(), "t2", "ls");
        assert_eq!(daemon.line(), "asked 2 once ls");
        let (run, ended, number, mut open, other) = if first {
            ("t1", one, 1, two, 2)
        } else {
            ("t2", two, 2, one, 1)
        };
        agent.starts(run);
        assert_eq!(daemon.line(), format!("ended {number} AnsweredAtTerminal"));
        ended.finish().assert_silent();
        daemon.quiet_for(Duration::from_millis(1_200));
        assert!(open.is_running());
        // What is left is certain now, so its answer has a result.
        daemon.tell(&format!("answer {other} c1"));
        assert!(!open.finish().stdout.is_empty());
        agent.starts(if first { "t2" } else { "t1" });
        assert_eq!(daemon.line(), format!("settled {other} true Ok(Started)"));
    }
}

/// The model asks for the same command twice in one message. Claude Code asks
/// about the second one only when the first has ended.
#[test]
fn a_question_ends_although_an_equal_call_was_not_asked_about_yet() {
    let (state, agent) = (State::new(), Agent::new());
    let daemon = Daemon::start(state.path());
    agent.calls("t1", "ls");
    agent.calls("t2", "ls");
    let ask = agent.event("PermissionRequest", "ls");
    let one = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 1 once ls");
    agent.starts("t1");
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    one.finish().assert_silent();
    let mut two = agent.hook(state.path(), &ask);
    assert_eq!(daemon.line(), "asked 2 once ls");
    daemon.quiet_for(Duration::from_millis(1_500));
    assert!(two.is_running());
}

/// The session ends while the call runs, and nobody is ever named.
#[test]
fn a_call_that_never_ends_has_no_proof() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    answered(&agent, &state, &mut daemon, "c1");
    agent.starts("t1");
    assert_eq!(daemon.line(), "settled 1 true Ok(Started)");
    assert_eq!(daemon.line(), "resumed 1");
    Hook::start(state.path(), &agent.event("SessionEnd", ""))
        .finish()
        .assert_silent();
    std::thread::sleep(Duration::from_millis(3_500));
    agent.ends_by("t1", "hook");
    daemon.quiet_for(Duration::from_millis(2_500));
}

/// Somebody at the terminal had let it run before the answer came, and the
/// transcript was too young to be sure that it was this call.
#[test]
fn a_call_that_ran_before_the_answer_was_somebody_elses_doing() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let hook = agent.asks(state.path(), "t1", "sleep 600");
    assert_eq!(daemon.line(), "asked 1 once sleep 600");
    agent.starts("t1");
    daemon.tell("answer 1 c1");
    hook.finish();
    assert_eq!(daemon.line(), "settled 1 true Ok(Lost)");
}

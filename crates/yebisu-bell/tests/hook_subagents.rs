//! Questions of subagents. Claude Code draws them only after the hook has
//! ended, so a hook may wait for a device only while nobody is at the terminal.

#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(target_os = "linux")]

mod hook_support;

use hook_support::{Daemon, Hook, State, agent::Agent};
use rustix::{
    fd::OwnedFd,
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
};
use serde_json::json;
use std::{
    fs::{File, FileTimes, OpenOptions},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

/// A process with a terminal, in the place of the agent.
struct Seat {
    process: Child,
    terminal: File,
    _other_end: OwnedFd,
}

impl Seat {
    fn new() -> Self {
        let other_end = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&other_end).unwrap();
        unlockpt(&other_end).unwrap();
        let name = ptsname(&other_end, Vec::new()).unwrap();
        let terminal = OpenOptions::new()
            .read(true)
            .write(true)
            .open(name.to_str().unwrap())
            .unwrap();
        let process = Command::new("sleep")
            .arg("60")
            .stdin(Stdio::from(terminal.try_clone().unwrap()))
            .spawn()
            .unwrap();
        Self {
            process,
            terminal,
            _other_end: other_end,
        }
    }

    /// The last key was pressed this long ago.
    fn idle(&self, time: Duration) {
        let then = SystemTime::now() - time;
        self.terminal
            .set_times(FileTimes::new().set_accessed(then))
            .unwrap();
    }

    fn asks(&self, agent: &Agent, state: &State, id: &str) -> Hook {
        let mut input = agent.event("PermissionRequest", id);
        input["agent_id"] = json!("a1b2");
        self.starts(agent, state, &input)
    }

    fn starts(&self, agent: &Agent, state: &State, input: &serde_json::Value) -> Hook {
        let mut command = agent.command(state.path());
        command.env("CLAUDE_PID", self.process.id().to_string());
        Hook::start_with(command, input.to_string().as_bytes())
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

const LONG: Duration = Duration::from_secs(600);

#[test]
fn it_waits_only_while_nobody_is_there() {
    let (state, agent, seat) = (State::new(), Agent::new(), Seat::new());
    let mut daemon = Daemon::start(state.path());
    seat.idle(Duration::ZERO);
    let left = seat.asks(&agent, &state, "one").finish();
    left.assert_silent();
    assert!(left.after < Duration::from_millis(900), "{:?}", left.after);
    assert_eq!(daemon.line(), "asked 1 terminal one");

    seat.idle(LONG);
    let mut hook = seat.asks(&agent, &state, "two");
    assert_eq!(daemon.line(), "asked 2 once two");
    // Longer than a client waits without hearing that somebody still cares.
    std::thread::sleep(Duration::from_secs(6));
    assert!(hook.is_running());
    // The session's dialogs come and go, the first question's among them. The
    // second one has none.
    let pid = seat.process.id().to_string();
    agent.says_as(&pid, "waiting");
    std::thread::sleep(Duration::from_millis(400));
    agent.says_as(&pid, "busy");
    assert_eq!(daemon.line(), "ended 1 AnsweredAtTerminal");
    daemon.quiet_for(Duration::from_millis(600));
    daemon.tell("answer 2 c1");
    assert!(!hook.finish().stdout.is_empty());
    daemon.quiet_for(Duration::from_millis(500));
    // No dialog was drawn, so nobody else can have let it run.
    let mut ran = agent.event("PostToolUse", "two");
    ran["agent_id"] = json!("a1b2");
    Hook::start(state.path(), &ran).finish().assert_silent();
    assert_eq!(daemon.line(), "settled 2 true Ok(Applied)");
    assert_eq!(daemon.line(), "resumed 2");
}

/// The devices are told later when somebody has just pressed a key there, and at
/// once when nobody has or nobody can know.
#[test]
fn a_question_says_whether_somebody_is_at_the_terminal() {
    let (state, agent, seat) = (State::new(), Agent::new(), Seat::new());
    let daemon = Daemon::start_with(state.path(), "SHOW_ATTENDED", "1");
    for (idle, attended) in [(Duration::from_secs(5), true), (LONG, false)] {
        seat.idle(idle);
        let input = agent.event("PermissionRequest", "ls");
        let _hook = seat.starts(&agent, &state, &input);
        assert_eq!(daemon.line(), format!("attended {attended}"));
        daemon.line();
    }
    let _hook = agent.asks(state.path(), "t1", "make");
    assert_eq!(daemon.line(), "attended false");
}

#[test]
fn a_person_who_comes_back_gets_the_dialog() {
    let (state, agent, seat) = (State::new(), Agent::new(), Seat::new());
    let mut daemon = Daemon::start(state.path());
    seat.idle(LONG);
    let hook = seat.asks(&agent, &state, "one");
    assert_eq!(daemon.line(), "asked 1 once one");
    seat.idle(Duration::ZERO);
    let back = Instant::now();
    assert_eq!(daemon.line(), "ended 1 Withdrawn");
    assert!(
        back.elapsed() < Duration::from_secs(4),
        "{:?}",
        back.elapsed()
    );
    hook.finish().assert_silent();
    // The devices keep showing it, but can no longer answer it.
    assert_eq!(daemon.line(), "asked 2 terminal one");
    daemon.tell("answer 1 c1");
    assert_eq!(daemon.line(), "dropped 1 false");
    let mut done = agent.event("SubagentStop", "");
    done["agent_id"] = json!("a1b2");
    Hook::start(state.path(), &done).finish().assert_silent();
    assert_eq!(daemon.line(), "ended 2 AnsweredAtTerminal");
}

/// The client leaves a listener that has no time, and the dialog appears.
#[test]
fn a_stalled_listener_leaves_the_question_to_the_terminal() {
    let (state, agent, seat) = (State::new(), Agent::new(), Seat::new());
    let daemon = Daemon::start_with(state.path(), "SUBAGENTS", "always");
    let hook = seat.asks(&agent, &state, "one");
    assert_eq!(daemon.line(), "asked 1 once one");
    daemon.signal("STOP");
    hook.finish().assert_silent();
    daemon.signal("CONT");
    assert_eq!(daemon.line(), "ended 1 Withdrawn");
    assert_eq!(daemon.line(), "asked 2 terminal one");
}

#[test]
fn the_owner_can_choose() {
    for (choice, idle, how) in [
        ("always", Duration::ZERO, "once"),
        ("never", LONG, "terminal"),
    ] {
        let (state, agent, seat) = (State::new(), Agent::new(), Seat::new());
        let daemon = Daemon::start_with(state.path(), "SUBAGENTS", choice);
        seat.idle(idle);
        let mut hook = seat.asks(&agent, &state, "one");
        assert_eq!(daemon.line(), format!("asked 1 {how} one"));
        daemon.quiet_for(Duration::from_secs(2));
        assert_eq!(hook.is_running(), choice == "always");
    }
}

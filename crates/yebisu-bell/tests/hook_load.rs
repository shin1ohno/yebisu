//! Many hooks at once, and how long one takes to start.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Daemon, Hook, State, agent::Agent, question};
use std::{
    collections::HashSet,
    io::Read as _,
    os::unix::{fs::PermissionsExt as _, net::UnixListener},
    time::{Duration, Instant},
};

const HOOKS: usize = 200;
/// `yebisu_bell::source::claude::HELD`: how many may wait at the same time.
const HELD: usize = yebisu_bell::source::claude::HELD;

#[test]
fn two_hundred_hooks_at_once() {
    let (state, agent) = (State::new(), Agent::new());
    let mut daemon = Daemon::start(state.path());
    let mut hooks: Vec<Hook> = (0..HOOKS)
        .map(|number| agent.asks(state.path(), &format!("t{number}"), &number.to_string()))
        .collect();

    // Every one of them is announced; the ones without a place are for the terminal.
    let mut once = Vec::new();
    let mut commands = HashSet::new();
    for _ in 0..HOOKS {
        let line = daemon.line();
        let words: Vec<&str> = line.split(' ').collect();
        assert_eq!(words[0], "asked", "{line}");
        let command: usize = words[3].parse().unwrap();
        assert!(commands.insert(command), "asked twice: {line}");
        if words[2] == "once" {
            once.push((words[1].to_owned(), command));
        }
    }
    assert_eq!(once.len(), HELD);

    // Reports still get through although every waiting place is taken.
    let (ended, command) = once.pop().unwrap();
    let ran = agent.event("PostToolUse", &command.to_string());
    Hook::start(state.path(), &ran).finish().assert_silent();
    assert_eq!(daemon.line(), format!("ended {ended} AnsweredAtTerminal"));

    // Each answer reaches exactly the hook that asked: odd ones are denied.
    for (episode, command) in &once {
        let (choice, decision) = if command % 2 == 1 {
            ("c2", "deny")
        } else {
            ("c1", "allow")
        };
        daemon.tell(&format!("answer {episode} {choice}"));
        let mut output = String::new();
        let stdout = hooks[*command].child.stdout.as_mut().unwrap();
        stdout.read_to_string(&mut output).unwrap();
        assert!(
            output.contains(&format!("\"{decision}\"")),
            "{command}: {output}"
        );
        assert_eq!(output.lines().count(), 1);
        agent.takes(&format!("t{command}"), decision);
        assert_eq!(daemon.line(), format!("settled {episode} true Ok(Applied)"));
    }
    // Their output has been read above; nobody else has printed anything.
    for hook in hooks {
        hook.finish().assert_silent();
    }
}

/// Printed, not judged: the machine that runs the tests is not the owner's.
#[test]
fn time_from_start_to_connection() {
    let state = State::new();
    let listener = UnixListener::bind(state.socket()).unwrap();
    std::fs::set_permissions(state.socket(), std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut times: Vec<Duration> = (0..100)
        .map(|_| {
            let started = Instant::now();
            let hook = Hook::start(state.path(), &question("ls"));
            let (stream, _) = listener.accept().unwrap();
            let connected = started.elapsed();
            drop(stream);
            hook.finish().assert_silent();
            connected
        })
        .collect();
    times.sort();
    println!(
        "start to connected, {} runs: median {:?}, 95% {:?}, longest {:?}",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1],
    );
    assert!(times[times.len() / 2] < Duration::from_millis(200));
}

//! `finished`: when a Herdr 2 terminal's command has ended (herdr-app #749).
use super::{Commands, Finished, LONG};
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;
use std::time::{Duration, Instant};

type Outcome = Result<(), Box<dyn std::error::Error>>;

/// The list of one terminal `t1` whose foreground is `argv` as `pid`.
fn list(argv: &[&str], pid: i32, more: Value) -> Result<Vec<Terminal>, serde_json::Error> {
    let mut value = json!({"address": "t1", "state": "live", "argv": ["zsh"], "pid": 100,
        "foreground": {"pid": pid, "name": argv.first(), "argv": argv}});
    if let (Some(value), Value::Object(more)) = (value.as_object_mut(), more) {
        value.extend(more);
    }
    Ok(vec![serde_json::from_value(value)?])
}

/// What a new detector tells after each of `lists`, `LONG` apart.
fn told(lists: &[Vec<Terminal>], apart: Duration) -> Vec<Vec<Finished>> {
    let start = Instant::now();
    let mut commands = Commands::default();
    let mut at = start;
    let mut told = Vec::new();
    for list in lists {
        commands.observe(list, at);
        told.push(commands.take());
        at += apart;
    }
    told
}

#[test]
fn issue_749_a_long_command_is_told_once_when_it_ends() -> Outcome {
    let shell = || list(&["zsh"], 100, json!({}));
    let cargo = || list(&["/usr/bin/cargo", "test"], 120, json!({}));
    let end = || Finished {
        address: "t1".into(),
        program: "cargo".into(),
    };
    let lists = [shell()?, cargo()?, shell()?, shell()?];
    assert_eq!(told(&lists, LONG), [vec![], vec![], vec![end()], vec![]]);
    // A new connection knows nothing of what ran before it.
    assert_eq!(told(&lists[2..], LONG), [vec![], vec![]]);
    // One the person waited for is no news.
    let short = told(&lists, Duration::from_secs(1));
    assert!(short.iter().all(Vec::is_empty), "{short:?}");
    // A second step belongs to the same command; an answer without a
    // foreground says nothing.
    let silent = list(&["x"], 1, json!({"foreground": null}))?;
    let steps = [
        cargo()?,
        silent,
        list(&["rustc"], 121, json!({}))?,
        shell()?,
    ];
    let ends = told(&steps, LONG / 2);
    assert_eq!(ends.iter().map(Vec::len).collect::<Vec<_>>(), [0, 0, 0, 1]);
    Ok(())
}

#[test]
fn issue_749_agents_and_scripts_are_read_right() -> Outcome {
    let shell = || list(&["-zsh"], 100, json!({}));
    // An agent's end is the agent's own news.
    let status = json!({"status": {"app": "claude", "state": "working"}});
    let agent = [
        list(&["claude"], 120, json!({}))?,
        list(&["claude"], 120, status)?,
        shell()?,
    ];
    assert!(told(&agent, LONG).iter().all(Vec::is_empty));
    // A script is a command although a shell runs it.
    let script = [list(&["bash", "build.sh"], 120, json!({}))?, shell()?];
    assert_eq!(told(&script, LONG)[1].len(), 1);
    // The prompt of a shell that a login program started.
    let login = [
        list(&["cargo"], 120, json!({"pid": 90}))?,
        list(&["-zsh"], 100, json!({"pid": 90}))?,
    ];
    assert_eq!(told(&login, LONG)[1].len(), 1);
    Ok(())
}

/// Every list and event that a session's poll takes reaches the detector.
#[test]
fn a_session_tells_of_a_command_that_its_list_no_longer_has() -> Outcome {
    let mailbox = super::StatusMailbox::default();
    let commands = || {
        let commands = mailbox.commands.lock();
        commands.unwrap_or_else(super::PoisonError::into_inner)
    };
    mailbox.note_now(&list(&["cargo", "test"], 120, json!({}))?);
    for (_, since) in commands().running.values_mut() {
        *since = since.checked_sub(LONG).ok_or("the clock is too young")?;
    }
    mailbox.note_now(&list(&["zsh"], 100, json!({}))?);
    let ended = commands().take();
    assert_eq!(ended.first().map(|end| &*end.program), Some("cargo"));
    Ok(())
}

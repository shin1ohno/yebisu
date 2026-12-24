//! Review of the adapters: what one request may cost. The daemon reads requests
//! on threads with 2 MiB of stack, so each case runs in a process of its own:
//! an overflow aborts the whole program and an endless one never comes back.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use yebisu_bell_core::{
    agent::claude::{Payload, prepare_with},
    policy::Policy,
};

const CASE: &str = "YEBISU_BELL_REVIEW_CASE";
/// Far more than any of these cases needs when its cost grows with its size.
const LIMIT: Duration = Duration::from_secs(if cfg!(debug_assertions) { 15 } else { 3 });

#[derive(Debug, PartialEq, Eq)]
enum End {
    Finished,
    /// Ended by a signal, for example the abort after a stack overflow.
    Died,
    TooSlow,
}

fn call(tool: &str, input: Value) -> Payload {
    let payload = json!({
        "hook_event_name": "PermissionRequest", "session_id": "s", "cwd": "/home/user/project",
        "tool_name": tool, "tool_input": input,
    });
    Payload::parse(payload.to_string().as_bytes()).unwrap()
}

fn command(text: &str) {
    assert!(text.len() <= 64 * 1024, "refused before it is read");
    let _ = Policy::default().command_risk(text);
}

fn work(case: &str) {
    let policy = Policy::default();
    match case {
        "harmless" => command("echo ok"),
        "wrappers" => command(&format!("{}ls", "env ".repeat(12_000))),
        "parameters" => command(&"${".repeat(16_000)),
        "arithmetic" => command(&"$((".repeat(16_000)),
        "find" => command(&format!("find .{}", " -exec find .".repeat(40))),
        "pipeline" => {
            let long = "aB ".repeat(19_000);
            command(&format!("psql {long}{}", "|psql x".repeat(1_000)));
        }
        "options" => {
            let options: Vec<Value> = (0..100_000)
                .map(|at| json!({ "label": format!("l{at}") }))
                .collect();
            let questions = json!([{ "question": "q", "options": options }]);
            let payload = call("AskUserQuestion", json!({ "questions": questions }));
            prepare_with(&payload, &policy, None).unwrap();
        }
        "edits" => {
            // 14 kB of arguments for a file of 4 MB.
            let edits: Vec<Value> = (0..255)
                .map(|at| {
                    let (old, new) = if at % 2 == 0 { ("x", "y") } else { ("y", "x") };
                    json!({ "old_string": old, "new_string": new, "replace_all": true })
                })
                .collect();
            let input = json!({ "file_path": "/home/user/project/x", "edits": edits });
            let file = "x".repeat(4 * 1024 * 1024);
            prepare_with(&call("MultiEdit", input), &policy, Some(&file)).unwrap();
        }
        other => panic!("no such case: {other}"),
    }
}

/// The body of the child process; without a case there is nothing to do.
#[test]
fn child() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || work(&case))
        .unwrap()
        .join()
        .unwrap();
}

fn end_of(case: &str) -> End {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child"])
        .env(CASE, case)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            if status.success() {
                return End::Finished;
            }
            let mut said = String::new();
            let _ = child.stderr.take().unwrap().read_to_string(&mut said);
            assert!(status.code().is_none(), "the case itself failed: {said}");
            return End::Died;
        }
        if started.elapsed() > LIMIT {
            child.kill().unwrap();
            child.wait().unwrap();
            return End::TooSlow;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_ordinary_command_passes_this_harness() {
    assert_eq!(end_of("harmless"), End::Finished);
}

#[test]
#[ignore = "finding: a nested command of 22 KB overflows the stack and aborts the daemon"]
fn nested_text_does_not_end_the_program() {
    for case in ["wrappers", "parameters", "arithmetic"] {
        assert_eq!(end_of(case), End::Finished, "{case}");
    }
}

#[test]
#[ignore = "finding: every nested find -exec doubles the time, 40 of them never end"]
fn a_nested_find_does_not_take_for_ever() {
    assert_eq!(end_of("find"), End::Finished);
}

#[test]
#[ignore = "finding: options, edits and pipelines cost the square of their size"]
fn large_requests_cost_what_their_size_costs() {
    let ends: Vec<_> = ["options", "edits", "pipeline"]
        .into_iter()
        .map(|case| (case, end_of(case)))
        .collect();
    assert!(
        ends.iter().all(|(_, end)| *end == End::Finished),
        "{ends:?}"
    );
}

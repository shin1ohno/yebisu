//! What may be concluded from a transcript, line by line.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::agent::Agent;
use serde_json::{Value, json};
use std::time::Instant;
use yebisu_bell::source::claude::{
    transcript::{By, Seen, Transcript, WRITTEN},
    watch::Wanted,
};

fn open(agent: &Agent, tool: &str, input: Value) -> Transcript {
    open_since(agent, tool, input, Instant::now() - WRITTEN)
}

fn open_since(agent: &Agent, tool: &str, input: Value, asked: Instant) -> Transcript {
    let path = agent.transcript().to_owned();
    Transcript::new(path, None, tool.to_owned(), input, asked)
}

/// What is known about the only call that can be the question's.
fn seen(transcript: &mut Transcript) -> Seen {
    match transcript.look(&[]).as_slice() {
        [call] => call.seen.clone(),
        [] => Seen::default(),
        several => panic!("not one call: {several:?}"),
    }
}

fn ids(transcript: &mut Transcript, others: &[&str]) -> Vec<String> {
    let others: Vec<String> = others.iter().map(ToString::to_string).collect();
    let calls = transcript.look(&others);
    calls.into_iter().map(|call| call.id).collect()
}

fn bash(command: &str) -> Value {
    json!({"command": command, "description": "質問"})
}

#[test]
fn only_this_call_counts() {
    let agent = Agent::new();
    agent.calls("old", "ls");
    agent.ends_by("old", "hook");
    agent.calls("this", "ls");
    agent.calls("other", "rm");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    assert_eq!(seen(&mut transcript), Seen::default());
    agent.starts("other");
    agent.takes("other", "allow");
    agent.ends_by("unheard-of", "hook");
    assert_eq!(seen(&mut transcript), Seen::default());
    agent.starts("this");
    assert!(seen(&mut transcript).started);
    agent.ends_by("this", "user_temporary");
    let end = seen(&mut transcript);
    assert_eq!((end.ended, end.by), (true, Some(By::Other)));
}

#[test]
fn a_call_is_found_although_its_input_was_completed() {
    let agent = Agent::new();
    // Claude Code adds defaults, and the plan from its file.
    let edit = json!({"file_path": "/a", "old_string": "x", "new_string": "y"});
    agent.calls_tool("edit", "Edit", &edit);
    agent.calls_tool("plan", "ExitPlanMode", &json!({}));
    let mut completed = edit;
    completed["replace_all"] = json!(false);
    let mut edit = open(&agent, "Edit", completed);
    let mut plan = open(&agent, "ExitPlanMode", json!({"plan": "# 計画"}));
    // Rewritten beyond recognition, but the only one of its tool.
    let mut other = open(&agent, "Edit", json!({"file_path": "/b"}));
    agent.takes("edit", "allow");
    agent.takes("plan", "allow");
    for transcript in [&mut edit, &mut plan, &mut other] {
        transcript.look(&[]);
    }
    // The first look came after the decision, so it belongs to the past.
    assert_eq!(seen(&mut edit), Seen::default());
    agent.calls_tool("again", "ExitPlanMode", &json!({}));
    agent.takes("again", "deny");
    let refused = By::Hook { allowed: false };
    assert_eq!(seen(&mut plan).by, Some(refused));
}

#[test]
fn equal_calls_are_not_guessed() {
    let agent = Agent::new();
    agent.calls("one", "ls");
    agent.calls("two", "ls");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    transcript.look(&[]);
    agent.starts("one");
    agent.takes("two", "allow");
    let calls = transcript.look(&[]);
    let known: Vec<_> = calls.iter().map(|call| call.seen.clone()).collect();
    assert_eq!((known[0].started, known[0].by), (true, None));
    let allowed = Some(By::Hook { allowed: true });
    assert_eq!((known[1].started, known[1].by), (false, allowed));
    // Another question is known to be about one of them.
    assert_eq!(ids(&mut transcript, &["two"]), ["one"]);
    assert_eq!(ids(&mut transcript, &["one", "two"]), [""; 0]);
}

#[test]
fn a_much_later_equal_call_is_another_question() {
    let agent = Agent::new();
    agent.calls("one", "ls");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    assert_eq!(ids(&mut transcript, &[]), ["one"]);
    agent.ends_by("one", "user_temporary");
    agent.calls("two", "ls");
    assert_eq!(ids(&mut transcript, &[]), ["one"]);
    // Whoever looks for the first time now asks about the second one.
    let mut next = open(&agent, "Bash", bash("ls"));
    assert_eq!(ids(&mut next, &[]), ["two"]);
    assert!(!next.is_past());
    agent.ends_by("two", "user_temporary");
    let mut late = open(&agent, "Bash", bash("ls"));
    assert_eq!(ids(&mut late, &[]), [""; 0]);
    assert!(late.is_past());
}

/// The hook is often faster than the line about its call.
#[test]
fn a_call_can_be_written_down_after_its_question() {
    let agent = Agent::new();
    let edit = |path: &str| json!({"file_path": path});
    agent.calls_tool("one", "Edit", &edit("/a"));
    let now = Instant::now();
    let mut same = open_since(&agent, "Edit", edit("/a"), now);
    let mut other = open_since(&agent, "Edit", edit("/b"), now);
    // The first one can be another question's.
    assert!(!same.is_written());
    assert_eq!(ids(&mut same, &[]), ["one"]);
    assert_eq!(ids(&mut other, &[]), [""; 0]);
    agent.calls_tool("two", "Edit", &edit("/a"));
    agent.calls_tool("three", "Edit", &edit("/b"));
    assert_eq!(ids(&mut same, &[]), ["one", "two"]);
    assert_eq!(ids(&mut other, &[]), ["three"]);
}

#[test]
fn a_hooks_record_says_what_it_decided() {
    let agent = Agent::new();
    let decided = [("allow", Some(true)), ("deny", Some(false)), ("ask", None)];
    for (number, (word, allowed)) in decided.into_iter().enumerate() {
        let id = number.to_string();
        agent.calls(&id, "ls");
        let mut transcript = open(&agent, "Bash", bash("ls"));
        transcript.look(&[]);
        agent.takes(&id, word);
        let by = allowed.map(|allowed| By::Hook { allowed });
        assert_eq!(seen(&mut transcript).by, by, "{word}");
        agent.ends_by(&id, "hook");
    }
}

#[test]
fn broken_lines_and_quotes_of_records_mean_nothing() {
    let agent = Agent::new();
    agent.calls("this", "ls");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    transcript.look(&[]);
    let record = json!({"type": "call-started", "toolUseId": "this"}).to_string();
    // The output of a command that prints a record.
    let quoted = json!({"type": "tool_result", "tool_use_id": "x", "content": record});
    agent.write_raw(&format!(
        "{}\n",
        json!({"type": "user", "message": {"content": [quoted]}})
    ));
    agent.write_raw("{\"type\":\"call-started\",\"toolUseId\":7}\n[]\n\"call-started\"\n\n");
    agent.write_raw("{\"type\":\"user\",\"message\":\"\\\"tool_result\\\"\"}\n");
    assert_eq!(seen(&mut transcript), Seen::default());
    // A line counts once its end is written.
    let (start, end) = record.split_at(20);
    agent.write_raw(start);
    assert_eq!(seen(&mut transcript), Seen::default());
    agent.write_raw(end);
    assert_eq!(seen(&mut transcript), Seen::default());
    agent.write_raw("\n");
    assert!(seen(&mut transcript).started);
}

#[test]
fn a_file_that_shrinks_or_is_none_proves_nothing() {
    let agent = Agent::new();
    agent.calls("this", "ls");
    let mut transcript = open(&agent, "Bash", bash("ls"));
    transcript.look(&[]);
    std::fs::write(agent.transcript(), "").unwrap();
    agent.starts("this");
    assert_eq!(seen(&mut transcript), Seen::default());
    std::fs::remove_file(agent.transcript()).unwrap();
    assert_eq!(seen(&mut transcript), Seen::default());
    let folder = agent.transcript().parent().unwrap().to_owned();
    let asked = Instant::now() - WRITTEN;
    let mut folder = Transcript::new(folder, None, "Bash".to_owned(), bash("ls"), asked);
    assert_eq!(seen(&mut folder), Seen::default());
}

#[test]
fn a_subagent_has_a_file_of_its_own() {
    let agent = Agent::new();
    let path = agent.transcript();
    let folder = path.with_extension("").join("subagents");
    std::fs::create_dir_all(&folder).unwrap();
    agent.calls("this", "ls");
    std::fs::copy(path, folder.join("agent-a1b2.jsonl")).unwrap();
    let (path_to, tool) = (path.to_owned(), "Bash".to_owned());
    let mut transcript = Transcript::new(path_to, Some("a1b2"), tool, bash("ls"), Instant::now());
    transcript.look(&[]);
    agent.starts("this");
    assert_eq!(seen(&mut transcript), Seen::default());
    std::fs::copy(path, folder.join("agent-a1b2.jsonl")).unwrap();
    assert!(seen(&mut transcript).started);
}

#[test]
fn what_an_answer_wanted_decides_what_a_record_proves() {
    let line = |decision: Value| {
        json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}})
            .to_string()
    };
    let run = Wanted::of(&line(json!({"behavior": "allow"}))).unwrap();
    let with = Wanted::of(&line(json!({"behavior": "allow", "updatedInput": {}}))).unwrap();
    let refuse = Wanted::of(&line(json!({"behavior": "deny", "message": "x"}))).unwrap();
    assert_eq!(
        [run, with, refuse],
        [Wanted::Run, Wanted::RunWith, Wanted::Refuse]
    );
    assert_eq!(Wanted::of(&line(json!({"behavior": "ask"}))), None);

    // Whether a running call shows that the answer was taken.
    assert_eq!(run.ran(), Some(true));
    assert_eq!(refuse.ran(), Some(false));
    assert_eq!(with.ran(), None);
}

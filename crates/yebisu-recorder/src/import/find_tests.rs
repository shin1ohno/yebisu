use super::*;
use crate::import::test_support::{Home, SESSION, THREAD, ok, some};
use std::{collections::BTreeMap, os::unix::fs::symlink};

fn walk(path: &Path, agent: Agent) -> (BTreeMap<String, Found>, Walk) {
    let root = some(ok(Root::open(path, agent)));
    let mut all = BTreeMap::new();
    let walk = root.walk(&mut |found| {
        all.insert(found.path.clone(), found);
    });
    (all, walk)
}

#[test]
fn every_kind_of_claude_record_is_found() {
    let home = Home::new();
    for path in [
        format!("{SESSION}.jsonl"),
        "-work/agent-0ld.jsonl".into(),
        format!("{SESSION}/subagents/agent-a1.jsonl"),
        format!("{SESSION}/subagents/workflows/wf_1/agent-b2.jsonl"),
        format!("{SESSION}/tool-results/b3.txt"),
        format!("{SESSION}/tool-results/toolu_1.json"),
        // None of these is a record.
        format!("{SESSION}/subagents/workflows/wf_1/agent-b2.meta.json"),
        format!("{SESSION}/subagents/workflows/wf_1/journal.jsonl"),
        format!("{SESSION}/tool-results/picture.png"),
        format!("{SESSION}/ccr-tip.json"),
        "-work/memory/MEMORY.md".into(),
        "loose.jsonl".into(),
    ] {
        home.write(&home.claude(&path), "{}\n");
    }
    let (found, walk) = walk(&home.claude(""), Agent::Claude);
    assert_eq!((walk.partial, walk.unseen), (false, 0));
    let kinds: Vec<_> = found
        .values()
        .map(|found| (found.kind, found.thread.as_str(), found.parent.as_deref()))
        .collect();
    let session = SESSION.trim_start_matches("-work/");
    let parent = format!("{SESSION}.jsonl");
    let parent = Some(parent.as_str());
    assert_eq!(
        kinds,
        [
            (Kind::Main, session, None),
            (Kind::SubAgent, "a1", parent),
            (Kind::SubAgent, "b2", parent),
            (Kind::Output, session, parent),
            (Kind::Output, session, parent),
            (Kind::SubAgent, "agent-0ld", None),
        ]
    );
    assert!(found.values().all(|found| found.id == found.path));
    assert!(found.values().all(|found| found.mark.size == 3));
}

#[test]
fn codex_records_keep_their_identity_when_they_move() {
    let home = Home::new();
    let name = format!("rollout-2026-12-21T10-00-00-{THREAD}.jsonl");
    home.write(&home.codex(&format!("sessions/2026/12/21/{name}")), "{}\n");
    // Being compressed: both are there, and the plain one counts.
    home.write(&home.codex(&format!("sessions/2026/12/21/{name}.zst")), "x");
    home.write(&home.codex("sessions/2026/12/21/notes.jsonl"), "x");
    home.write(&home.codex("sessions/rollout-x-1.jsonl"), "x");
    home.write(&home.codex("log/rollout.jsonl"), "x");
    let (found, _) = walk(&home.codex(""), Agent::Codex);
    let ids: Vec<_> = found.values().map(|f| (f.id.as_str(), f.packed)).collect();
    assert_eq!(ids, [(THREAD, false)]);

    let packed = codex(&format!("archived_sessions/{name}.zst"));
    assert!(packed.is_some_and(|found| found.id == THREAD && found.packed));
}

#[test]
fn links_and_pipes_are_not_followed() {
    let home = Home::new();
    let outside = home.path().join("outside");
    home.write(&outside.join("agent-x.jsonl"), "{}\n");
    home.write(&home.claude("-work/real.jsonl"), "{}\n");
    let link = |from: &Path, to: &str| ok(symlink(from, home.claude(to)));
    link(&outside, "-linked");
    link(&outside, "-work/memory");
    link(&outside.join("agent-x.jsonl"), "-work/notes.md");
    link(&outside.join("agent-x.jsonl"), "-work/link.jsonl");
    ok(rustix::fs::mkfifoat(
        rustix::fs::CWD,
        home.claude("-work/pipe.jsonl"),
        Mode::from_raw_mode(0o600),
    )
    .or_else(|error| {
        if cfg!(target_os = "macos") {
            Ok(())
        } else {
            Err(error)
        }
    }));
    let (found, walk) = walk(&home.claude(""), Agent::Claude);
    // A linked directory, a linked record and the pipe are told of; the two
    // that never held records are not.
    let pipes = u64::from(!cfg!(target_os = "macos"));
    assert_eq!((walk.partial, walk.unseen), (false, 2 + pipes));
    assert_eq!(found.keys().collect::<Vec<_>>(), ["-work/real.jsonl"]);

    // Replaced after the walk.
    let root = some(ok(Root::open(&home.claude(""), Agent::Claude)));
    assert!(ok(root.open_file("-work/real.jsonl")).is_some());
    for path in [
        "-work/link.jsonl",
        "-work/pipe.jsonl",
        "-linked/agent-x.jsonl",
        "-work",
        "-work/../-work/real.jsonl",
        "../../outside/agent-x.jsonl",
        "/etc/passwd",
        "",
    ] {
        assert!(ok(root.open_file(path)).is_none(), "{path}");
    }
}

#[test]
fn an_agent_that_was_never_used_has_no_root() {
    let home = Home::new();
    assert!(ok(Root::open(&home.codex(""), Agent::Codex)).is_none());
    home.write(&home.codex("config.toml"), "x");
    assert!(walk(&home.codex(""), Agent::Codex).0.is_empty());
}

#[test]
fn what_is_not_looked_at_is_counted() {
    let home = Home::new();
    home.write(&home.claude("-work/real.jsonl"), "{}\n");
    // One level more than any record has been seen at, and one more than that.
    let deep = |levels: usize| {
        let more = "/x".repeat(levels - 4);
        home.claude(&format!("{SESSION}/subagents{more}/agent-1.jsonl"))
    };
    home.write(&deep(9), "{}\n");
    let (found, first) = walk(&home.claude(""), Agent::Claude);
    assert_eq!((found.len(), first.unseen), (2, 0));
    home.write(&deep(10), "{}\n");
    let (found, first) = walk(&home.claude(""), Agent::Claude);
    assert_eq!((found.len(), first.unseen, first.partial), (2, 1, false));

    // macOS refuses such names.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"-w\xffrk");
        ok(std::fs::create_dir(home.claude("").join(name)));
        let name = std::ffi::OsStr::from_bytes(b"\xff.jsonl");
        ok(std::fs::write(home.claude("-work").join(name), "{}\n"));
        let (found, second) = walk(&home.claude(""), Agent::Claude);
        assert_eq!((found.len(), second.unseen), (2, 3));
    }
}

/// Says nothing when the test runs as root, who can read everything.
#[test]
fn a_directory_that_cannot_be_read_is_counted() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    home.write(&home.claude("-work/real.jsonl"), "{}\n");
    home.write(&home.claude("-other/hidden.jsonl"), "{}\n");
    let closed = home.claude("-other");
    for mode in [0o000, 0o400] {
        let set = |mode| {
            ok(std::fs::set_permissions(
                &closed,
                PermissionsExt::from_mode(mode),
            ))
        };
        set(mode);
        let is_closed = std::fs::metadata(closed.join("hidden.jsonl")).is_err();
        let (found, walk) = walk(&home.claude(""), Agent::Claude);
        set(0o700);
        if is_closed {
            assert_eq!((found.len(), walk.unseen, walk.partial), (1, 1, true));
        }
    }
}

#[test]
fn a_receiver_is_not_told_the_projects_directory() {
    use crate::import::test_support::{SECRET, StandIn};
    let named = |path: &str| {
        let mut found = some(classify(Agent::Claude, path));
        found.name(&StandIn);
        found.names
    };
    let main = named("-w-ghp-0123/s1.jsonl");
    assert_eq!((main.address.as_str(), main.parent), ("s1.jsonl", None));
    let agent = named("-w-ghp-0123/s1/subagents/agent-a.jsonl");
    assert_eq!(agent.address, "s1/subagents/agent-a.jsonl");
    assert_eq!(agent.parent.as_deref(), Some("s1.jsonl"));
    let output = named(&format!("-w/s1/tool-results/{SECRET}.txt"));
    assert_eq!(output.address, "s1/tool-results/[MASKED].txt");
    let old = named(&format!("-w/agent-{SECRET}.jsonl"));
    assert_eq!(old.thread, "agent-[MASKED]");
}

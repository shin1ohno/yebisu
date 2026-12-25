//! What the owner wants kept out: directories, forgotten records, secrets in
//! names, and files of ours among those of the agents.

use super::{
    test_support::{
        Home, Kept, SECRET, SESSION, StandIn, answer, claude_row, codex_header, codex_row, ok,
        result, rollout, run, typed, whole,
    },
    *,
};
use serde_json::json;
use std::{fs, os::unix::fs::symlink};

fn main_file(home: &Home) -> PathBuf {
    home.claude(&format!("{SESSION}.jsonl"))
}

fn human(kept: &Kept) -> Vec<&str> {
    kept.texts(Voice::Human)
}

fn without(directory: &str) -> Kept {
    Kept {
        unwanted: Some(directory.into()),
        ..Kept::default()
    }
}

/// The first line of a real session: it has a date, and no directory.
fn queued() -> String {
    let row = json!({ "type": "queue-operation", "operation": "enqueue",
        "timestamp": "2026-12-20T10:00:00.100Z", "content": "hidden" });
    format!("{row}\n")
}

fn inside(directory: &str, rows: &[String]) -> String {
    rows.concat()
        .replace("\"/work\"", &format!("\"{directory}\""))
}

#[test]
fn an_excluded_directory_is_known_before_anything_is_told() {
    let home = Home::new();
    let rows = [queued(), inside("/private/x", &[typed(1, "hidden")])];
    home.write(&main_file(&home), rows.concat());
    home.write(
        &home.claude(&format!("{SESSION}/tool-results/a.txt")),
        "hidden\n",
    );
    // A sub-agent whose lines name no directory.
    let row = json!({ "type": "user", "timestamp": "2026-12-20T10:00:03Z",
        "message": { "content": "hidden" } });
    home.write(
        &home.claude(&format!("{SESSION}/subagents/agent-1.jsonl")),
        format!("{row}\n"),
    );
    let mut kept = without("/private");
    let mut importer = home.importer();
    let pass = ok(importer.pass(&StandIn, &mut kept, whole()));
    assert_eq!((pass.files, pass.read, pass.unwanted), (3, 0, 3));
    assert_eq!(kept.asked, vec![Some("/private/x".to_owned()); 3]);
    assert!(kept.begun.is_empty() && kept.lines.is_empty() && kept.facts.is_empty());
    let pass = ok(importer.pass(&StandIn, &mut kept, whole()));
    assert_eq!((pass.unwanted, kept.asked.len()), (0, 3));
    drop(importer);
    // The same three, where nothing is excluded.
    let mut kept = Kept::default();
    assert_eq!(home.pass(&mut kept).read, 3);
    assert_eq!(kept.lines.len(), 3);
    assert!(
        kept.begun
            .iter()
            .all(|(_, record, _)| record.cwd == "/private/x")
    );
}

#[test]
fn a_file_from_nobody_knows_where_is_asked_about_as_that() {
    let home = Home::new();
    let output = home.claude(&format!("{SESSION}/tool-results/a.txt"));
    home.write(&output, "whose?\n");
    let mut importer = home.importer();
    let mut kept = without("/private");
    for asked in [1, 1] {
        ok(importer.pass(&StandIn, &mut kept, whole()));
        assert_eq!((kept.asked.len(), kept.lines.len()), (asked, 0));
    }
    assert_eq!(kept.asked, [None]);
    // Its session turns up, and answers for it.
    home.write(&main_file(&home), typed(1, "one"));
    ok(importer.pass(&StandIn, &mut kept, whole()));
    ok(importer.pass(&StandIn, &mut kept, whole()));
    assert_eq!(kept.texts(Voice::ToolOutput), ["whose?"]);
}

#[test]
fn a_session_that_enters_an_excluded_directory_is_silent_there() {
    let home = Home::new();
    let rows = [
        typed(1, "before"),
        inside(
            "/private",
            &[
                typed(2, "hidden"),
                run(3, "c", "cat hidden"),
                result(4, "c", false, "hidden"),
            ],
        ),
        // A line without a directory is from where the last one was.
        format!("{}\n", json!({ "type": "ai-title", "aiTitle": "hidden" })),
        typed(5, "after"),
        inside("/private/deeper", &[typed(6, "hidden")]),
    ];
    let path = main_file(&home);
    home.write(&path, rows.concat());
    home.write(
        &home.claude(&format!("{SESSION}/tool-results/a.txt")),
        "hidden\n",
    );
    let mut kept = without("/private");
    let pass = home.pass(&mut kept);
    // Five lines, and the output, which may be from either place.
    assert_eq!((pass.read, pass.unwanted, pass.damaged), (1, 6, 0));
    assert_eq!(human(&kept), ["before", "after"]);
    // Another importer goes on in the same directory.
    let title = format!("{}\n", json!({ "type": "ai-title", "aiTitle": "hidden" }));
    home.append(&path, &title);
    home.append(&path, &typed(7, "back"));
    // It asks about the output again, and leaves out the title.
    assert_eq!(home.pass(&mut kept).unwanted, 2);
    assert_eq!(human(&kept), ["before", "after", "back"]);
    assert!(!kept.everything().contains("hidden"));

    let place =
        |second, directory: &str| codex_row("turn_context", second, json!({ "cwd": directory }));
    let say = |second, text: &str| {
        let message = json!({ "type": "message", "role": "user", "content": text });
        codex_row("response_item", second, message)
    };
    let rows = [
        codex_header(),
        say(1, "before"),
        place(2, "/private"),
        say(3, "hidden"),
        place(4, "/work"),
        say(5, "after"),
    ];
    let home = Home::new();
    home.write(&home.codex(&rollout("sessions")), rows.concat());
    let mut kept = without("/private");
    assert_eq!(home.pass(&mut kept).unwanted, 2);
    assert_eq!(human(&kept), ["before", "after"]);
}

#[test]
fn a_forgotten_record_stays_away_whatever_became_of_its_file() {
    let home = Home::new();
    let path = main_file(&home);
    let title = json!({ "type": "ai-title", "aiTitle": "a private title" });
    let content = [typed(1, "private"), format!("{title}\n")].concat();
    home.write(&path, &content);
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let uid = kept.begun[0].0;
    // Claude Code removes old records.
    ok(fs::remove_file(&path));
    let mut importer = home.importer();
    for _ in 0..3 {
        ok(importer.pass(&StandIn, &mut kept, whole()));
    }
    assert_eq!(importer.known(), 0);
    assert!(ok(importer.forget(uid)));
    let state = || String::from_utf8_lossy(&ok(fs::read(home.state()))).into_owned();
    assert!(!state().contains("private"));
    drop(importer);
    home.write(&path, [&*content, &typed(2, "more")].concat());
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!((pass.files, pass.read, kept.begun.len()), (1, 0, 0));
}

#[test]
fn a_record_can_be_forgotten_before_it_is_found() {
    let home = Home::new();
    let path = main_file(&home);
    home.write(&path, typed(1, "private"));
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let uid = kept.begun[0].0;
    // The state was lost; the owner's wish is not.
    ok(fs::remove_file(home.state()));
    let mut importer = home.importer();
    assert!(!ok(importer.forget(uid)));
    drop(importer);
    for _ in 0..3 {
        home.append(&path, &typed(2, "more"));
        let mut kept = Kept::default();
        let pass = home.pass(&mut kept);
        assert_eq!((pass.read, kept.begun.len(), kept.lines.len()), (0, 0, 0));
    }
}

#[test]
fn a_secret_in_a_directory_name_is_not_told_with_the_files_path() {
    let home = Home::new();
    // Claude names the project's directory after the working directory.
    let project = format!("-w-{SECRET}");
    let project = [&*project, &project.replace('_', "-")];
    for project in project {
        let session = SESSION.replace("-work", project);
        let rows = inside(
            &format!("/w/{SECRET}"),
            &[
                typed(1, "one"),
                run(2, &format!("call {SECRET}"), "sleep 1"),
                answer(3, None, json!([])).replace("msg_3", SECRET),
            ],
        );
        home.write(&home.claude(&format!("{session}.jsonl")), rows);
        home.write(
            &home.claude(&format!("{session}/tool-results/{SECRET}.txt")),
            "x\n",
        );
        let agent = format!("{session}/subagents/agent-{SECRET}.jsonl");
        home.write(&home.claude(&agent), typed(1, "two"));
    }
    let mut kept = Kept::default();
    assert_eq!(home.pass(&mut kept).read, 6);
    let state = String::from_utf8_lossy(&ok(fs::read(home.state()))).into_owned();
    for told in [kept.everything(), state] {
        assert!(told.contains("[MASKED]"));
        for hidden in ["0123456789abcdef", "ghp"] {
            assert!(!told.contains(hidden), "{hidden}");
        }
    }
    // The files of a session still find each other.
    let (sessions, beside): (Vec<_>, Vec<_>) = kept
        .begun
        .iter()
        .map(|(_, record, _)| record)
        .partition(|record| record.parent.is_none());
    assert_eq!((sessions.len(), beside.len()), (2, 4));
    assert!(
        beside
            .iter()
            .all(|record| record.parent.as_ref() == Some(&sessions[0].address))
    );
}

#[test]
fn a_secret_at_the_cut_of_a_long_path_is_masked_whole() {
    let home = Home::new();
    let long = format!("/w/{}/{SECRET}", "d".repeat(1010));
    let row = claude_row(
        "user",
        1,
        json!({ "cwd": long, "message": { "content": "x" } }),
    );
    home.write(&main_file(&home), row);
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let cwd = &kept.begun[0].1.cwd;
    assert!(cwd.ends_with("d/[MASKED]"), "{cwd}");
}

#[test]
fn the_state_is_never_among_the_agents_files() {
    let home = Home::new();
    home.write(&main_file(&home), typed(1, "one"));
    home.write(&home.codex(&rollout("sessions")), codex_header());
    ok(symlink(
        home.path().join(".claude"),
        home.path().join("link"),
    ));
    ok(symlink(home.codex("sessions"), home.path().join("deep")));
    ok(fs::create_dir(home.path().join("x")));
    let names = |path: &str| {
        let mut names: Vec<_> = ok(fs::read_dir(home.path().join(path)))
            .map(|entry| ok(entry).file_name())
            .collect();
        names.sort();
        names
    };
    let before = (names(".claude"), names(".codex"), names("."));
    let open = |path: &str| {
        let roots = Roots::of_home(home.path(), None);
        Importer::open(HostId([7; 16]), roots, &home.path().join(path)).map(|_| ())
    };
    for path in [
        ".claude/projects/state",
        ".claude/yebisu/state",
        ".codex/state",
        "link/state",
        "link/yebisu/state",
        "deep/a/b/state",
        "x/../.claude/yebisu/state",
        "x/../link/yebisu/state",
    ] {
        assert!(matches!(open(path), Err(Error::StateInside)), "{path}");
    }
    let nowhere = open("missing/../.claude/yebisu/state");
    assert!(matches!(nowhere, Err(Error::StatePath)));
    assert_eq!((names(".claude"), names(".codex"), names(".")), before);
    ok(open("x/../state/records"));
    assert!(home.state().exists());

    // The agents' directories may come later, and be links themselves.
    let home = Home::new();
    let roots = Roots::of_home(home.path(), Some(home.path().join("none")));
    let state = home.path().join("none/yet/state");
    let refused = Importer::open(HostId([7; 16]), roots, &state);
    assert!(matches!(refused, Err(Error::StateInside)));
}

#[test]
fn one_importer_at_a_time_uses_a_state() {
    let home = Home::new();
    let open = || {
        let roots = Roots::of_home(home.path(), None);
        Importer::open(HostId([7; 16]), roots, &home.state()).map(|_| ())
    };
    let first = home.importer();
    assert!(matches!(open(), Err(Error::Busy)));
    drop(first);
    ok(open());
}

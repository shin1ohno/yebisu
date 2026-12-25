//! Whole imports: a home directory in, lines and facts out.

use super::{
    test_support::{
        Home, Kept, SECRET, SESSION, StandIn, THREAD, answer, claude_row, codex_header, codex_row,
        ok, result, rollout, run, some, typed, whole,
    },
    *,
};
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant, SystemTime},
};

const KEY: &str = "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA7Yv\nqVb0cGl2YXRl\n-----END RSA PRIVATE KEY-----";

fn main_file(home: &Home) -> PathBuf {
    home.claude(&format!("{SESSION}.jsonl"))
}

fn human(kept: &Kept) -> Vec<&str> {
    kept.texts(Voice::Human)
}

#[test]
fn only_what_is_new_is_read_again() {
    let home = Home::new();
    let file = main_file(&home);
    let next = typed(3, "three\nfour\n\nfive");
    let (half, rest) = next.split_at(40);
    home.write(
        &file,
        format!("{}{}{half}", typed(1, "one"), typed(2, "two")),
    );
    let mut kept = Kept::default();
    let first = home.pass(&mut kept);
    assert_eq!((first.files, first.read, first.rows), (1, 1, 3));
    assert_eq!(kept.unread().len(), 1);
    assert_eq!(human(&kept), ["one", "two"]);
    assert_eq!(home.pass(&mut kept).read, 0);

    // The state is on the disk: every pass here has an importer of its own.
    home.append(&file, rest);
    let second = home.pass(&mut kept);
    assert_eq!((second.read, second.rows), (1, 1));
    assert_eq!(human(&kept), ["one", "two", "three", "four", "five"]);
    // "four" stands directly below "three"; before "five" is a blank line.
    let joins: Vec<_> = kept.lines.iter().map(|(_, line)| line.joins_next).collect();
    assert_eq!(joins, [false, false, true, false, false]);
    let offset = (typed(1, "one").len() + typed(2, "two").len()) as u64;
    let (uid, _, from) = &kept.begun[1];
    assert_eq!((*uid, *from), (kept.begun[0].0, offset));
    let (_, line) = &kept.lines[2];
    assert_eq!((line.place.uid, line.place.seq), (*uid, offset));
    assert_eq!(line.until, line.place.at);
}

#[test]
fn a_record_is_the_same_terminal_on_every_run() {
    let home = Home::new();
    home.write(&main_file(&home), typed(1, "one"));
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let (uid, record, _) = &kept.begun[0];
    let id = format!("{SESSION}.jsonl");
    let address = id.trim_start_matches("-work/");
    let created = Moment(1_797_760_801_500);
    assert_eq!(
        *uid,
        TerminalUid::new(HostId([7; 16]), "claude_record", &id, created)
    );
    assert_eq!(record.origin, yebisu_recall::model::Origin::ClaudeRecord);
    assert_eq!(
        (record.session.as_str(), record.created),
        (address, created)
    );
    assert_eq!(record.address, address);
    assert_eq!(record.cwd, "/work");
    assert!(record.argv.is_empty());
    // The rest is known once the file was read.
    let last = some(kept.records.last());
    assert_eq!(last.labels["branch"], "main");
    assert_eq!(last.name.as_deref(), Some("one"));
}

#[test]
fn a_file_that_was_replaced_starts_again() {
    let home = Home::new();
    let file = main_file(&home);
    home.write(&file, [typed(1, "one"), typed(2, "two")].concat());
    let mut kept = Kept::default();
    home.pass(&mut kept);
    // The same session, its end rewritten: the same terminal from byte 0.
    home.write(&file, [typed(1, "one"), typed(3, "other")].concat());
    home.pass(&mut kept);
    assert_eq!(kept.begun[1].2, 0);
    assert_eq!(kept.begun[1].0, kept.begun[0].0);
    assert_eq!(human(&kept), ["one", "other"]);
    // Shorter, and it begins at another moment: another terminal.
    home.write(&file, typed(5, "new"));
    home.pass(&mut kept);
    assert_eq!(kept.forgotten, [kept.begun[0].0]);
    assert_ne!(kept.begun[2].0, kept.begun[0].0);
    assert_eq!(human(&kept), ["new"]);
    // Without any moment there is nothing to tell yet.
    let bare = "{\"type\":\"last-prompt\",\"lastPrompt\":\"x\"}\n";
    home.write(&file, bare);
    home.pass(&mut kept);
    assert_eq!((kept.begun.len(), human(&kept)), (3, vec!["new"]));
    home.append(&file, &typed(7, "late"));
    home.pass(&mut kept);
    assert_eq!(human(&kept), ["late"]);
    assert_eq!(kept.begun[3].1.created, Moment(1_797_760_807_500));
    assert_eq!(kept.forgotten.len(), 2);
    // Copied to another inode with the same content: nothing new.
    let content = ok(fs::read(&file));
    ok(fs::remove_file(&file));
    home.write(&file, content);
    let pass = home.pass(&mut kept);
    assert_eq!((pass.rows, kept.begun[4].2 > 0), (0, true));
}

#[test]
fn no_secret_reaches_the_receiver_or_the_state() {
    let home = Home::new();
    let split = SECRET.replace("345", "3\u{1b}[31m45");
    let text = |text: &str| json!([{ "type": "text", "text": text }]);
    let input = json!([{ "type": "tool_use", "id": "i", "name": "Bash", "input": {
        "command": format!("curl -H {SECRET} && git commit -m {SECRET}"),
        "description": SECRET, "deep": [{ "x": SECRET }],
    }}]);
    let question = json!([{ "type": "tool_use", "id": "q", "name": "AskUserQuestion",
        "input": { "questions": [{ "question": format!("use {SECRET}?") }] } }]);
    let failed = json!({ "isApiErrorMessage": true, "message": { "content": text(SECRET) } });
    let rows = [
        claude_row(
            "user",
            1,
            json!({ "cwd": format!("/w/{SECRET}"), "gitBranch": SECRET,
                "message": { "content": format!("{SECRET}\n{KEY}") } }),
        ),
        answer(
            2,
            Some("tool_use"),
            text(&format!("say {split} and {KEY} end")),
        ),
        answer(3, Some("tool_use"), input),
        result(4, "i", false, &format!("[main 1a2b3c4] {split}\n{KEY}")),
        answer(5, Some("tool_use"), question),
        claude_row("assistant", 6, failed),
        claude_row(
            "ai-title",
            7,
            json!({ "aiTitle": format!("title {SECRET}") }),
        ),
        run(8, "open", &format!("never ends {SECRET}")),
    ];
    home.write(&main_file(&home), rows.concat());
    home.write(
        &home.claude(&format!("{SESSION}/tool-results/a.txt")),
        format!("{SECRET}\n{}\n{KEY}\n", "filler\n".repeat(20_000)),
    );
    let agent = format!("{SESSION}/subagents/agent-1");
    home.write(&home.claude(&format!("{agent}.jsonl")), typed(1, "x"));
    let meta = json!({ "description": SECRET }).to_string();
    home.write(&home.claude(&format!("{agent}.meta.json")), meta);
    let call = json!({ "type": "function_call", "name": "shell", "call_id": "1",
        "arguments": json!({ "command": ["bash", "-lc", SECRET] }).to_string() });
    let rows = [codex_header(), codex_row("response_item", 1, call)];
    home.write(&home.codex(&rollout("sessions")), rows.concat());
    let name = json!({ "id": THREAD, "thread_name": SECRET });
    home.write(&home.codex("session_index.jsonl"), format!("{name}\n"));

    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!((pass.read, pass.damaged), (4, 0));
    let everything = kept.everything();
    let state = String::from_utf8_lossy(&ok(fs::read(home.state()))).into_owned();
    assert!(everything.matches("[MASKED]").count() > 15, "{everything}");
    assert!(everything.contains("[KEY]") && state.contains("[MASKED]"));
    for hidden in [
        SECRET,
        "0123456789abcdef",
        "MIIEowIBAAKCAQEA7Yv",
        "qVb0cGl2YXRl",
    ] {
        assert!(!everything.contains(hidden));
        assert!(!state.contains(hidden));
    }
}

#[test]
fn nothing_is_lost_or_doubled_when_the_receiver_fails() {
    let home = Home::new();
    let file = main_file(&home);
    home.write(&file, typed(1, "one"));
    let mut importer = home.importer();
    let mut kept = Kept::default();
    ok(importer.pass(&StandIn, &mut kept, whole()));
    home.append(&file, &typed(2, "two"));
    kept.full = true;
    let refused = importer.pass(&StandIn, &mut kept, whole());
    assert!(matches!(refused, Err(Error::NotKept(_))));
    // What was not kept is lost with the receiver's memory.
    kept.lines.truncate(1);
    kept.facts.truncate(1);
    kept.full = false;
    home.append(&file, &typed(3, "three"));
    ok(importer.pass(&StandIn, &mut kept, whole()));
    assert_eq!(human(&kept), ["one", "two", "three"]);
    assert_eq!(kept.facts.len(), 3);
}

#[test]
fn a_pass_stops_at_its_limit_and_goes_on() {
    let home = Home::new();
    let rows: Vec<String> = (0..50).map(|n| typed(n, &format!("text {n}"))).collect();
    home.write(&main_file(&home), rows.concat());
    home.write(
        &home.claude(&format!("{SESSION}/tool-results/a.txt")),
        (0..30_000)
            .map(|n| format!("row {n}\n"))
            .collect::<String>(),
    );
    let mut all = Kept::default();
    home.pass(&mut all);

    ok(fs::remove_file(home.state()));
    let mut parts = Kept::default();
    let mut passes = 0;
    let pace = Pace {
        bytes: 2000,
        rest: 0.01,
    };
    while ok(home.importer().pass(&StandIn, &mut parts, pace)).more {
        passes += 1;
        assert!(passes < 100);
    }
    assert!(passes > 5, "{passes}");
    // Newest first, so the files may come in another order.
    for lines in [&mut parts.lines, &mut all.lines] {
        lines.sort_by_key(|(_, line)| line.place.uid);
    }
    assert!(parts.lines == all.lines);
    assert_eq!(parts.kinds(), all.kinds());
}

#[test]
fn a_tool_output_file_is_read_when_it_is_settled() {
    let home = Home::new();
    let path = home.claude(&format!("{SESSION}/tool-results/a.txt"));
    home.write(&path, "whole\nno end");
    let mut kept = Kept::default();
    ok(fs::write(&path, "whole\nno end"));
    let early = home.pass(&mut kept);
    assert_eq!((early.read, early.more, kept.begun.len()), (0, false, 0));
    let file = ok(fs::File::options().append(true).open(&path));
    ok(file.set_modified(SystemTime::now() - Duration::from_secs(60)));
    home.pass(&mut kept);
    assert_eq!(kept.texts(Voice::ToolOutput), ["whole", "no end"]);
    assert_eq!(home.pass(&mut kept).read, 0);
    let (_, record, _) = &kept.begun[0];
    let session = SESSION.trim_start_matches("-work/");
    assert_eq!(record.parent, Some(format!("{session}.jsonl")));

    let blocks = json!([{ "type": "text", "text": "in\nblocks" }]);
    let path = home.claude(&format!("{SESSION}/tool-results/b.json"));
    home.write(&path, blocks.to_string());
    let mut kept = Kept::default();
    home.pass(&mut kept);
    assert_eq!(kept.texts(Voice::ToolOutput), ["in", "blocks"]);
}

#[test]
fn what_cannot_be_read_is_told() {
    let home = Home::new();
    let long = format!("\"{}\"\n", "x".repeat(lines::MAX_LINE));
    let rows = [
        typed(1, "one"),
        "{\"type\":\"user\",\"message\"\n".into(),
        "\n".into(),
        long.clone(),
        typed(2, "two"),
    ];
    home.write(&main_file(&home), rows.concat());
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!((pass.damaged, pass.too_long, pass.rows), (1, 1, 5));
    assert_eq!(human(&kept), ["one", "two"]);
    let first = rows[0].len() as u64;
    let second = rows[1].len() as u64;
    assert_eq!(
        kept.unread(),
        [
            (first, Some(second)),
            (first + second + 1, Some(long.len() as u64))
        ]
    );
}

#[test]
fn moments_never_step_back_or_run_ahead() {
    let home = Home::new();
    let dated = |date: &str, text: &str| {
        let row = json!({ "type": "user", "timestamp": date, "message": { "content": text } });
        format!("{row}\n")
    };
    let rows = [
        dated("2026-12-20T10:00:05Z", "a"),
        dated("2026-12-20T10:00:03Z", "b"),
        dated("2999-01-01T00:00:00Z", "c"),
        dated("yesterday", "d"),
        dated("2026-12-20T10:00:09Z", "e"),
    ];
    home.write(&main_file(&home), rows.concat());
    let mut kept = Kept::default();
    home.pass(&mut kept);
    let seconds: Vec<_> = kept
        .lines
        .iter()
        .map(|(_, line)| line.place.at.0 / 1000 - 1_797_760_800)
        .collect();
    assert_eq!(seconds, [5, 5, 5, 5, 9]);
}

#[test]
fn a_codex_thread_is_followed_through_its_moves() {
    let home = Home::new();
    let said = |second, text: &str| {
        let message = json!({ "type": "message", "role": "user", "content": text });
        codex_row("response_item", second, message)
    };
    let plain = home.codex(&rollout("sessions/2026/12/21"));
    let content = [codex_header(), said(1, "one")].concat();
    home.write(&plain, &content);
    let mut kept = Kept::default();
    home.pass(&mut kept);
    // Archived, compressed, then unpacked to go on.
    ok(fs::remove_file(&plain));
    let archived = home.codex(&format!("{}.zst", rollout("archived_sessions")));
    let more = [content, said(2, "two")].concat();
    home.write(&archived, ok(zstd::encode_all(more.as_bytes(), 3)));
    home.pass(&mut kept);
    assert_eq!(human(&kept), ["one", "two"]);
    ok(fs::remove_file(&archived));
    home.write(&plain, [more, said(3, "three")].concat());
    let last = home.pass(&mut kept);
    assert_eq!((last.rows, human(&kept).len()), (1, 3));
    assert!(kept.begun.iter().all(|(uid, ..)| *uid == kept.begun[0].0));
    assert!(kept.forgotten.is_empty());
}

#[test]
fn the_owner_decides_what_is_read() {
    let home = Home::new();
    let file = main_file(&home);
    home.write(&file, typed(1, "one"));
    let mut importer = home.importer();
    let mut kept = Kept {
        unwanted: Some("/work".into()),
        ..Kept::default()
    };
    assert_eq!(ok(importer.pass(&StandIn, &mut kept, whole())).unwanted, 1);
    assert_eq!(ok(importer.pass(&StandIn, &mut kept, whole())).unwanted, 0);
    assert!(kept.begun.is_empty() && kept.lines.is_empty());
    assert_eq!((importer.known(), kept.asked.len()), (0, 1));
    drop(importer);
    // Wanted after all, by a recorder that was told so when it started.
    kept.unwanted = None;
    home.pass(&mut kept);
    assert_eq!(human(&kept), ["one"]);

    let mut importer = home.importer();
    assert!(ok(importer.forget(kept.begun[0].0)));
    assert!(!ok(importer.forget(kept.begun[0].0)));
    home.append(&file, &typed(2, "two"));
    assert_eq!(ok(importer.pass(&StandIn, &mut kept, whole())).read, 0);
    drop(importer);
    assert_eq!(home.pass(&mut kept).read, 0);
}

#[test]
fn the_agents_own_files_are_only_read() {
    let home = Home::new();
    home.write(&main_file(&home), typed(1, "one"));
    home.write(&home.codex(&rollout("sessions")), codex_header());
    let listing = || {
        let mut all = Vec::new();
        let mut open = vec![home.path().join(".claude"), home.path().join(".codex")];
        while let Some(path) = open.pop() {
            let meta = ok(fs::symlink_metadata(&path));
            if meta.is_dir() {
                open.extend(ok(fs::read_dir(&path)).map(|entry| ok(entry).path()));
            }
            all.push((path, meta.len(), ok(meta.modified())));
        }
        all.sort();
        all
    };
    let before = listing();
    home.pass(&mut Kept::default());
    assert_eq!(listing(), before);
}

/// A small generator, so that a failure can be repeated.
struct Chance(u64);

impl Chance {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }
}

#[test]
fn damaged_records_never_stop_an_import() {
    let block = json!([{ "type": "tool_use", "id": "x", "name": "Bash",
        "input": { "command": "a \u{1b}[31m", "x": [[1, "y"], { "z": null }] } }]);
    let rows = [
        typed(
            1,
            "<system-reminder>x</system-reminder> 日本語 \u{1b}]8;;x\u{7}",
        ),
        answer(2, Some("tool_use"), block),
        result(3, "x", true, "Exit code 1\n\u{1b}Pabc"),
        codex_header(),
        codex_row(
            "response_item",
            4,
            json!({ "type": "function_call", "name": "shell",
            "call_id": "1", "arguments": "{\"command\":[\"bash\",\"-lc\",\"ls\"]}" }),
        ),
    ]
    .concat()
    .into_bytes();
    let mut chance = Chance(20_261_224);
    let home = Home::new();
    for round in 0..300 {
        let mut damaged = rows.clone();
        for _ in 0..=chance.below(12) {
            let at = chance.below(damaged.len());
            match chance.below(4) {
                0 => damaged[at] = chance.below(256) as u8,
                1 => damaged.truncate(at + 1),
                2 => {
                    damaged.remove(at);
                    damaged.push(b'\n');
                }
                _ => damaged.insert(at, b"\\\"{}[]\n"[chance.below(7)]),
            }
        }
        home.write(&home.claude(&format!("-r/{round}.jsonl")), &damaged);
        let id = format!("{round:08}-81c0-7800-8aa1-bbab2a035a53");
        let codex = home.codex(&rollout("sessions").replace(THREAD, &id));
        home.write(
            &codex,
            String::from_utf8_lossy(&damaged).replace(THREAD, &id),
        );
    }
    let mut kept = Kept::default();
    let pass = home.pass(&mut kept);
    assert_eq!(pass.files, 600);
    assert!(pass.damaged > 50 && kept.lines.len() > 300, "{pass:?}");
    assert!(
        kept.lines
            .iter()
            .all(|(_, line)| !line.text.contains('\u{1b}'))
    );
}

#[test]
fn hostile_shapes_are_bounded() {
    let deep =
        |open: &str, close: &str| format!("{}1{}", open.repeat(200_000), close.repeat(200_000));
    let input = |value: &str| {
        let row = answer(
            1,
            None,
            json!([{ "type": "tool_use", "name": "x", "input": "HERE" }]),
        );
        row.replace("\"HERE\"", value)
    };
    let output = |value: &str| result(1, "x", false, "HERE").replace("\"HERE\"", value);
    let many = format!("{{{}\"z\":\"end\"}}", "\"a\":1,".repeat(300_000));
    let home = Home::new();
    let rows = [
        input(&deep("[", "]")),
        input(&deep("{\"a\":", "}")),
        output(&deep("[", "]")),
        output(&deep("{\"a\":", "}")),
        input(&many),
        typed(2, &"<system-reminder>".repeat(100_000)),
        typed(3, &"<system-reminder></system-reminder>".repeat(100_000)),
        typed(4, &"\u{1b}[".repeat(200_000)),
        typed(5, &"\u{8}x".repeat(200_000)),
        typed(6, "the end"),
    ];
    home.write(&main_file(&home), rows.concat());
    let mut kept = Kept::default();
    let started = Instant::now();
    let pass = home.pass(&mut kept);
    assert_eq!(pass.rows, 10);
    assert_eq!(human(&kept).last(), Some(&"the end"));
    assert!(kept.texts(Voice::ToolInput).contains(&"z: end"));
    assert!(started.elapsed() < Duration::from_secs(60));
    assert!(some(kept.lines.last()).1.text.len() <= text::MAX_LINE);
}

//! With the recorder's own masking rules in place of a stand-in.

use super::{
    test_support::{Home, Kept, SESSION, answer, claude_row, ok, run, typed, whole},
    *,
};
use crate::mask::Rules;
use serde_json::json;
use std::{collections::HashSet, fs};

fn rules() -> Rules {
    ok(Rules::load(b"not a secret"))
}

fn main_file(home: &Home) -> PathBuf {
    home.claude(&format!("{SESSION}.jsonl"))
}

/// A list under a name, in a row of its own, as the rules let it be told.
fn list_of(name: &str, items: impl Iterator<Item = String>) -> (Kept, Pass) {
    let items: Vec<String> = items.map(|item| format!("\"{item}\"")).collect();
    let input = format!("{{\"{name}\":[{}]}}", items.join(","));
    let block = json!([{ "type": "tool_use", "id": "i", "name": "x", "input": "HERE" }]);
    let row = answer(1, Some("tool_use"), block).replace("\"HERE\"", &input);
    let home = Home::new();
    home.write(&main_file(&home), row);
    let mut kept = Kept::default();
    let pass = ok(home.importer().pass(&rules(), &mut kept, whole()));
    (kept, pass)
}

#[test]
fn a_long_list_of_secrets_is_masked_or_told_as_missing() {
    const MANY: usize = 6000;
    // There are more items than names in one line, so some stand without theirs.
    let long = "x".repeat(100);
    let words = |n| format!("blue-horse-{n:05}");
    let digits = |n| format!("{:06}", 100_000 + n);
    for (name, item, is_secret) in [
        (
            format!("{long}_db_password"),
            &words as &dyn Fn(usize) -> String,
            true,
        ),
        (format!("{long}_api_key"), &words, true),
        (format!("{long} login code"), &digits, true),
        (format!("{long} colour"), &words, false),
        (format!("{long} number"), &digits, false),
    ] {
        let (kept, pass) = list_of(&name, (0..MANY).map(item));
        let shown = kept.texts(Voice::ToolInput);
        let shown = shown.iter().map(|line| line.rsplit(": ").next());
        let shown: HashSet<_> = shown.flatten().collect();
        let clear = (0..MANY).filter(|n| shown.contains(&*item(*n))).count();
        assert_eq!(clear, if is_secret { 0 } else { MANY }, "{name}");
        assert_eq!(pass.damaged, u64::from(is_secret), "{name}");
    }
}

#[test]
fn no_known_secret_is_told_with_a_path_or_kept_in_the_state() {
    const KEY: &str = "AKIAQ3EGRTZLMNOPXWVU";
    let home = Home::new();
    let session = SESSION.replace("-work", &format!("-w-{KEY}"));
    let rows = [
        claude_row(
            "user",
            1,
            json!({ "cwd": format!("/w/{KEY}"), "message": { "content": "one" } }),
        ),
        run(2, KEY, &format!("AWS_ACCESS_KEY_ID={KEY} ls")),
        typed(3, "two"),
    ];
    home.write(&home.claude(&format!("{session}.jsonl")), rows.concat());
    home.write(
        &home.claude(&format!("{session}/tool-results/{KEY}.txt")),
        "x\n",
    );
    let mut kept = Kept::default();
    let pass = ok(home.importer().pass(&rules(), &mut kept, whole()));
    assert_eq!((pass.read, pass.damaged), (2, 0));
    let state = String::from_utf8_lossy(&ok(fs::read(home.state()))).into_owned();
    for told in [kept.everything(), state] {
        assert!(told.contains("****") && !told.contains(&KEY[4..]));
    }
}

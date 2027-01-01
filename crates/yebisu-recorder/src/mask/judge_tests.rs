//! A page as a whole.

use super::*;
use crate::mask::tests::rules;

fn judged(rows: &[&str]) -> Vec<(&'static str, Vec<String>)> {
    let rules = rules();
    let mut page = Page::default();
    for (at, row) in rows.iter().enumerate() {
        page.push_text(row, at as u64 * 1_000);
    }
    let verdict = judge(
        &mut page,
        &rules,
        &Scanner::default(),
        &Before::default(),
        &mut Clean::default(),
    );
    let texts = |find: &Find| {
        find.places
            .iter()
            .map(|place| page.text[place.clone()].to_owned())
            .collect()
    };
    verdict
        .finds
        .iter()
        .map(|find| (find.kind, texts(find)))
        .collect()
}

#[test]
fn a_random_value_alone_is_found_and_a_column_is_not() {
    const LONE: &str = "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=";
    let alone = vec![("isolated-random", vec![LONE.to_owned()])];
    assert_eq!(judged(&["$ echo $KEY", LONE, "$ "]), alone);
    assert_eq!(judged(&[LONE]), alone);
    assert_eq!(judged(&["", LONE]), alone);
    let other = "abcdefghijklmnopqrstuvwxyz0123456789abcdefgh";
    assert_eq!(judged(&[LONE, other, "end"]), []);
    assert_eq!(judged(&["x", other, LONE]), []);
    assert_eq!(judged(&["use", &format!("{LONE} for it")]), []);
    // A path or an address is no value of the same column.
    for place in [
        "/home/mika/work/lemon-tree",
        "projects/lemon-tree/src/main.rs",
        "https://example.com/a/long/address",
    ] {
        assert_eq!(
            judged(&["$ pwd; make-one", place, LONE, "$ "]),
            alone,
            "{place}"
        );
        assert_eq!(
            judged(&["$ make-one; pwd", LONE, place, "$ "]),
            alone,
            "{place}"
        );
        assert_eq!(judged(&["-----BEGIN PUBLIC KEY-----", place, LONE]), []);
    }
    // Nor is the prompt of a shell, which stays below the value while nobody types.
    for prompt in [
        "mika@host:~/work$",
        "mika@host:~/work/lemon-tree$ ",
        "root@host:/srv/lemon-tree#",
        "[mika@host]~/lemon-tree%",
        "~/work/lemon-tree>",
    ] {
        let printed = format!("{prompt} make-one");
        for rows in [
            vec![LONE, prompt],
            vec![&printed, LONE, prompt],
            vec![prompt, LONE, prompt],
        ] {
            assert_eq!(judged(&rows), alone, "{rows:?}");
        }
    }
    let backwards: String = LONE.trim_end_matches('=').chars().rev().collect();
    assert_eq!(judged(&["$", LONE, &backwards, "$"]).len(), 2);
    assert_eq!(
        judged(&["$", LONE, &backwards, LONE, &backwards, LONE, "$"]),
        []
    );
    assert_eq!(
        judged(&["-----BEGIN PUBLIC KEY-----", LONE, &backwards]),
        []
    );
}

#[test]
fn only_what_looks_secret_is_learned() {
    let learned = |value: &str, kind, shape| -> Vec<String> {
        let lessons = lessons(kind, shape, value);
        lessons
            .into_iter()
            .map(|(value, _)| value.to_string())
            .collect()
    };
    assert_eq!(
        learned("ghp_a1B2c3D4e5", "vendor-token", Shape::Known),
        ["ghp_a1B2c3D4e5"]
    );
    assert_eq!(
        learned("sk-folding-cube-container-one", "openai-key", Shape::Known),
        Vec::<String>::new()
    );
    assert_eq!(
        learned("self.next_token()", "config-secret", Shape::Labelled),
        Vec::<String>::new()
    );
    assert_eq!(
        learned("hunter2hunter2", "url-credential", Shape::Known),
        Vec::<String>::new()
    );
    let line = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7";
    let block =
        format!("-----BEGIN PRIVATE KEY-----\\n{line}\\nq7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUa\\n");
    assert_eq!(
        learned(&block, "private-key", Shape::Known),
        [line, "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUa"]
    );
}

#[test]
fn a_word_next_to_a_value_is_no_part_of_it() {
    let token = "sk-ant-api03-Zx8Qw7Er6Ty5";
    let found = judged(&[&format!("│ {token} │"), "│ Compiling the rest        │"]);
    let broken = found.iter().find(|(_, places)| places.len() == 2);
    assert_eq!(
        broken.map(|(_, places)| places[1].as_str()),
        Some("Compiling")
    );
    let rules = rules();
    let mut page = Page::default();
    page.push_text(&format!("│ {token} │"), 0);
    page.push_text("│ Compiling the rest        │", 1_000);
    for find in judge(
        &mut page,
        &rules,
        &Scanner::default(),
        &Before::default(),
        &mut Clean::default(),
    )
    .finds
    {
        assert!(
            find.lessons
                .iter()
                .all(|(value, _)| !value.contains("Comp"))
        );
    }
}

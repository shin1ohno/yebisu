//! The small line diff.

use yebisu_bell_core::agent::diff::{Scope, hunks};

/// Applies a diff with line numbers, as `patch` would, to texts that end with a
/// line feed.
fn apply(old: &str, diff: &str) -> Option<String> {
    let lines: Vec<&str> = old.split_inclusive('\n').collect();
    let mut out = String::new();
    let mut at = 0;
    for line in diff.split_inclusive('\n') {
        if let Some(header) = line.strip_prefix("@@ -") {
            let range = header.split(' ').next()?;
            let (start, count) = range.split_once(',').unwrap_or((range, "1"));
            let start: usize = start.parse().ok()?;
            let start = if count == "0" { start } else { start - 1 };
            out.push_str(&lines.get(at..start)?.concat());
            at = start;
        } else if let Some(line) = line.strip_prefix('+') {
            out.push_str(line);
        } else {
            let text = line.get(1..)?;
            let own = lines.get(at)?;
            if own.trim_end_matches('\n') != text.trim_end_matches('\n') {
                return None;
            }
            if line.starts_with(' ') {
                out.push_str(own);
            }
            at += 1;
        }
    }
    out.push_str(&lines.get(at..)?.concat());
    Some(out)
}

#[test]
fn equal_texts_have_no_hunks() {
    for text in ["", "a", "a\n", "a\nb"] {
        assert_eq!(hunks(text, text, 3, Scope::File), "");
    }
}

#[test]
fn hunks_look_like_those_of_git() {
    let old: String = (1..=30).map(|at| format!("{at}\n")).collect();
    let new = old
        .replace("\n5\n", "\nfive\n")
        .replace("\n9\n", "\n")
        .replace("\n25\n", "\n25\nx\n");
    assert_eq!(
        hunks(&old, &new, 1, Scope::File),
        "@@ -4,3 +4,3 @@\n 4\n-5\n+five\n 6\n@@ -8,3 +8,2 @@\n 8\n-9\n 10\n@@ -25,2 +24,3 @@\n 25\n+x\n 26\n"
    );
    assert_eq!(
        hunks(&old, &new, 0, Scope::File),
        "@@ -5 +5 @@\n-5\n+five\n@@ -9 +8,0 @@\n-9\n@@ -25,0 +25 @@\n+x\n"
    );
    // Hunks that would touch become one.
    assert!(
        hunks(&old, &new, 3, Scope::File).starts_with("@@ -2,11 +2,10 @@\n 2\n 3\n 4\n-5\n+five\n")
    );
    assert_eq!(
        hunks("", "a\nb\n", 3, Scope::File),
        "@@ -0,0 +1,2 @@\n+a\n+b\n"
    );
    assert_eq!(hunks("a\n", "", 3, Scope::File), "@@ -1 +0,0 @@\n-a\n");
}

#[test]
fn the_end_of_a_file_is_part_of_it() {
    let marker = "\\ No newline at end of file\n";
    assert_eq!(
        hunks("a\n", "a", 3, Scope::File),
        format!("@@ -1 +1 @@\n-a\n+a\n{marker}")
    );
    assert_eq!(
        hunks("a", "a\nb\n", 3, Scope::File),
        format!("@@ -1 +1,2 @@\n-a\n{marker}+a\n+b\n")
    );
    // Both sides agree, so there is nothing to say.
    assert_eq!(hunks("a", "b", 3, Scope::File), "@@ -1 +1 @@\n-a\n+b\n");
    assert_eq!(hunks("", "b", 3, Scope::Fragment), "@@\n+b\n");
    assert_eq!(
        hunks("a\n", "a", 3, Scope::Fragment),
        format!("@@\n-a\n+a\n{marker}")
    );
}

#[test]
fn line_endings_are_visible_when_they_differ() {
    assert_eq!(
        hunks("a\r\nb\r\n", "a\r\nc\r\n", 0, Scope::File),
        "@@ -2 +2 @@\n-b\n+c\n"
    );
    assert_eq!(
        hunks("a\r\n", "a\n", 0, Scope::File),
        "@@ -1 +1 @@\n-a␍\n+a\n"
    );
}

#[test]
fn diffs_of_many_random_texts_rebuild_the_new_text() {
    // A small generator, so a failure repeats.
    let mut state = 7_u64;
    let mut next = |bound: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % bound
    };
    for round in 0..2_000 {
        let mut text =
            |lines: u64| -> String { (0..lines).map(|_| format!("{}\n", next(5))).collect() };
        let (old, new) = (text(round % 13), text(round % 11));
        for context in [0, 1, 3] {
            let diff = hunks(&old, &new, context, Scope::File);
            assert_eq!(
                apply(&old, &diff).as_deref(),
                Some(new.as_str()),
                "{old:?} {new:?}\n{diff}"
            );
        }
    }
}

#[test]
fn large_texts_are_replaced_in_one_piece() {
    let old = "a\n".repeat(20_000);
    let new = "b\n".repeat(20_000);
    let diff = hunks(
        &format!("x\n{old}y\n"),
        &format!("x\n{new}y\n"),
        3,
        Scope::File,
    );
    assert!(diff.starts_with("@@ -1,20002 +1,20002 @@\n x\n-a\n"));
    assert!(diff.ends_with("+b\n y\n"));
    assert_eq!(diff.lines().count(), 40_003);
}

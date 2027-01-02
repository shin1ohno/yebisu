use super::*;

fn rows(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_owned()).collect()
}

#[test]
fn a_row_ended_where_the_next_word_had_room() {
    assert!(ended("cd app", "npm ci", 80));
    assert!(ended("", "npm ci", 8) && ended("npm ci", " ", 8));
    let full = "a".repeat(66);
    assert!(ended(&full, "abc", 80));
    assert!(!ended(&full, "abcd", 80));
    assert!(!ended(&"長".repeat(33), "abcd ef", 80));
}

#[test]
fn a_command_is_joined_at_the_rows_that_did_not_end() {
    let command = rows(&["git status", "  git push", "--force main", " && ls"]);
    assert_eq!(
        join(&command, "", 100),
        "git status\n  git push\n--force main\n && ls"
    );
    assert_eq!(
        join(&command, "", 20),
        "git statusgit push--force main && ls"
    );
    assert_eq!(
        join(&command, " ", 20),
        "git status git push --force main && ls"
    );
}

#[test]
fn a_break_that_may_stand_in_a_word_stays_in_sight() {
    for (above, below, between) in [
        ("start with", "`npm ci`", " "),
        ("common file commands) for", "this session", " "),
        ("git clean * commands in", "/home/own", " "),
        ("npm run build", "&& npm publish", " "),
        ("cat, continue,", "and ls", " "),
        ("auto mode ·", "auto mode", " "),
        ("古いストアを今すぐ", "消す", ""),
        ("run --rm -v /", "srv/www:/work", "\n"),
        ("rm -rf ./build-", "output", "\n"),
        ("https://x.dev/a?", "b=1", "\n"),
        ("この変更は", "CI を直す", "\n"),
    ] {
        assert_eq!(mend(above, below, 80), between, "{above} {below}");
    }
    // A word with no room in a row of its own was cut between two letters.
    let word = "x".repeat(72);
    assert_eq!(mend(&word, "xx and more", 80), "\n");
    assert_eq!(mended(&rows(&["a b", "c /", "d"]), 80), "a b c /\nd");
}

#[test]
fn a_long_gap_is_told_in_words() {
    let gap = |count: usize| format!("ls{}; rm x", " ".repeat(count));
    assert_eq!(close(&gap(24)), gap(24));
    assert_eq!(close(&gap(300)), "ls ‹300 spaces› ; rm x");
    assert_eq!(
        close(&format!("{}rm x", " ".repeat(40))),
        " ‹40 spaces› rm x"
    );
}

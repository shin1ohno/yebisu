//! Where a command is cut, and that nothing of it goes missing.
use super::*;

fn rows(command: &str) -> Vec<(String, bool)> {
    split(command)
        .into_iter()
        .map(|segment| (segment.text, segment.joined))
        .collect()
}

fn texts(command: &str) -> Vec<String> {
    rows(command).into_iter().map(|(text, _)| text).collect()
}

#[test]
fn each_command_stands_on_its_own_row() {
    assert_eq!(
        rows("npm ci && npm test | tee out.log; rm -rf x || true\nls"),
        [
            ("npm ci".into(), false),
            ("&& npm test".into(), true),
            ("| tee out.log".into(), true),
            ("; rm -rf x".into(), true),
            ("|| true".into(), true),
            ("ls".into(), false),
        ]
    );
}

#[test]
fn quotes_groups_and_redirections_are_not_cut() {
    for command in [
        "echo 'a; b && c' \"d | e\"",
        "echo $(a; b | c)",
        "make 2>&1 &> log",
        "sleep 5 &",
        "echo a\\;b",
        "ls # a; b",
    ] {
        assert_eq!(texts(command), [command], "{command}");
    }
    assert_eq!(texts("echo \"it's\" ; ls"), ["echo \"it's\"", "; ls"]);
}

#[test]
fn what_it_cannot_read_stays_as_written() {
    let here = "cat <<EOF\na; b\nEOF";
    assert_eq!(texts(here), ["cat <<EOF", "a; b", "EOF"]);
    assert_eq!(texts("echo 'open; ls"), ["echo 'open; ls"]);
}

#[test]
fn no_character_is_lost() {
    for command in [
        "a&&b||c;d|e",
        "for i in 1 2; do echo $i; done",
        "x='1;2' y=\"3|4\" cmd | sed 's/a;b/c/' && { q; r; }",
        "a \\\n  && b",
    ] {
        let squeeze = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(squeeze(&texts(command).concat()), squeeze(command));
    }
}

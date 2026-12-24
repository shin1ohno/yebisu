use super::last_words;

fn words(rows: &[&str]) -> String {
    last_words(&rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>())
}

#[test]
fn the_last_line_that_says_something() {
    let screen = [
        "● Ran cargo test --workspace",
        "  214 passed; 0 failed in 31 s",
        "",
        "╭──────────────────────╮",
        "│ >                    │",
        "╰──────────────────────╯",
        "  ? for shortcuts",
    ];
    assert_eq!(words(&screen), "214 passed; 0 failed in 31 s");
}

#[test]
fn a_short_last_line_brings_the_one_above() {
    assert_eq!(
        words(&["Merged the release branch", "Done", "› "]),
        "Merged the release branch · Done"
    );
    assert_eq!(words(&["終わりました"]), "終わりました");
}

#[test]
fn an_empty_screen_says_nothing() {
    assert_eq!(words(&["", "› ", "────"]), "");
}

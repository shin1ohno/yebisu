use super::*;

fn rows(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

fn found(text: &str) -> Option<(Layout, usize, Vec<String>)> {
    let dialog = find(&rows(text))?;
    Some((dialog.layout, dialog.top, dialog.lines.words))
}

const RULE: &str = "──────────────────────────────";

#[test]
fn a_dialog_under_a_rule_has_a_margin_everywhere() {
    let text = format!("● Working\n{RULE}\n Bash command\n\n rm x\n ────\n");
    let (layout, top, words) = found(&text).unwrap_or_else(|| panic!("none"));
    assert_eq!((layout, top), (Layout::Ruled, 2));
    assert_eq!(words, ["Bash command", "rm x", "────"]);
    // Where a row stands at the left edge, the rule may be a part of it.
    assert_eq!(found(&format!("{RULE}\nrm x\n")), None);
    assert_eq!(found(&format!("rm x\n{RULE}\n")), None, "nothing below it");
    // A line of the text is no wider than the text.
    let wide = "x".repeat(40);
    assert_eq!(found(&format!("rm x\n{RULE}\n {wide}\n")), None);
}

#[test]
fn bars_go_only_where_the_program_drew_them() {
    let text = format!("{RULE}\n │ one\n\n │ a\n │ │ b\n │\n │ c\n");
    let dialog = find(&rows(&text)).unwrap_or_else(|| panic!("none"));
    assert_eq!(dialog.lines.words, ["│ one", "a", "│ b", "c"]);
    assert_eq!(dialog.lines.gaps, [1, 3]);
}

#[test]
fn a_frame_holds_what_its_sides_hold() {
    let text = "● x\n╭──────╮\n│ a    │\n│ ╭──╮ │\n│ │ ╰ │ │\n│ ╰──╯ │\n│ b    │\n";
    let dialog = find(&rows(text)).unwrap_or_else(|| panic!("none"));
    assert_eq!((dialog.layout, dialog.top), (Layout::Boxed, 2));
    assert_eq!(dialog.lines.words, ["a", "╰", "b"]);
    assert_eq!(dialog.lines.parts, [1, 2]);
    assert_eq!(found("╭──────╮\n│ a    │\n b\n"), None, "a side is missing");
}

#[test]
fn a_title_counts_two_columns_from_the_edge() {
    let title = "Would you like to run the following command?";
    let text = format!("• Working\n  {title}\n  $ ls\n");
    let (layout, top, words) = found(&text).unwrap_or_else(|| panic!("none"));
    assert_eq!((layout, top), (Layout::Titled, 1));
    assert_eq!(words, [title, "$ ls"]);
    for text in [
        format!("{title}\n  $ ls\n"),
        format!("  │ {title}\n  $ ls\n"),
        format!("  {title}\n• Working\n"),
        format!("  I asked: {title}\n"),
    ] {
        assert_eq!(found(&text), None, "{text}");
    }
}

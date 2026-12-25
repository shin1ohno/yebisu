//! The words of a quote, its place in a draft, and the bar's row with it.
use super::{items, on_lines_of_its_own, quoted};
use crate::shell::edit_bar::{EditBarItem, fit};

fn quote(text: &str) -> String {
    quoted(text).unwrap_or_else(|| panic!("{text:?} is no quote"))
}

#[test]
fn issue_1110_every_line_gets_its_mark_and_no_blanks_that_fill_a_row() {
    assert_eq!(quote("fix a\nfix b"), "> fix a\n> fix b");
    // Indentation stays; an empty row inside is part of the same quote.
    assert_eq!(quote("  if x:   \n   \n    y  "), ">   if x:\n>\n>     y");
    assert_eq!(quote("\n  \none\n\n"), "> one", "the rows around the text");
    assert_eq!(quote("日本語　 \n> two"), "> 日本語\n> > two");
    for nothing in ["", "   ", "\n \n", "\u{200b}\u{1b}"] {
        assert_eq!(quoted(nothing), None, "{nothing:?}");
    }
}

#[test]
fn issue_1110_terminal_text_brings_no_hidden_character_and_no_unmarked_line() {
    // Each of these ends a line once it is in the draft.
    for end in ["\n", "\r", "\r\n", "\u{2028}", "\u{2029}"] {
        assert_eq!(quote(&format!("a{end}run it")), "> a\n> run it", "{end:?}");
    }
    assert_eq!(
        quote("a\u{1b}[201~b\u{202e}c\u{200b}d\u{2066}e\u{9b}f\u{0}\u{e0041}"),
        "> a[201~bcdef"
    );
    // The joiner of an emoji is no hidden text.
    assert_eq!(quote("👩\u{200d}💻\tx"), "> 👩\u{200d}💻\tx");
}

#[test]
fn issue_691_a_quote_has_lines_of_its_own_in_the_draft() {
    for (before, breaks) in [("", ""), ("a", "\n\n"), ("a\n", "\n"), ("a\n\n", "")] {
        assert_eq!(
            on_lines_of_its_own(before, "> q"),
            format!("{breaks}> q\n\n"),
            "{before:?}"
        );
    }
}

#[test]
fn issue_1110_a_narrow_bar_leaves_quote_to_the_menu_and_keeps_cancel() {
    use EditBarItem::{Cancel, Copy, CopyOneLine, Paste, PasteImage, Quote};
    let all = items(true, true);
    assert_eq!(all, [Copy, CopyOneLine, Quote, Paste, PasteImage, Cancel]);
    assert!(items(false, true).is_empty());
    assert!(!items(true, false).contains(&Quote));
    // 64 + 140 + 74 + 68 + 112 + 44, 5 dividers and a 10 px margin each side.
    assert_eq!(fit(all.clone(), 527., EditBarItem::width).shown, all);
    // Quote gives way first. Under 452 Paste image goes too, and its room
    // is enough for Quote again.
    for width in [526.9, 452.] {
        let row = fit(all.clone(), width, EditBarItem::width);
        assert_eq!(row.overflow, [Quote], "{width}");
    }
    for width in [451.9, 414.] {
        let row = fit(all.clone(), width, EditBarItem::width);
        assert_eq!(row.overflow, [PasteImage], "{width}");
    }
    let narrow = fit(all, 413.9, EditBarItem::width);
    assert_eq!(narrow.overflow, [Quote, PasteImage]);
    assert_eq!(narrow.shown, [Copy, CopyOneLine, Paste, Cancel]);
}

/// The layer that XCTest reads is off in this build, so the sources say which
/// identifier each control has.
#[test]
fn issue_1110_quote_has_its_own_identifiers() {
    let one_line = |source: &str| source.split_whitespace().collect::<String>();
    let bar = one_line(include_str!("../edit_bar.rs"));
    assert!(
        bar.contains("EditBarItem::Quote=>{crate::qa_ax::mark(crate::qa_ax::ids::EDIT_BAR_QUOTE,")
    );
    let menu = one_line(include_str!("../overflow_menu.rs"));
    assert!(menu.contains("Self::Quote=>crate::qa_ax::mark(ids::MENU_QUOTE,label)"));
}

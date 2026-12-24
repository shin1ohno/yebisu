//! Editing one line in UTF-16 offsets.
use yebisu_input::{Document, document::Step};

#[test]
fn marked_text_is_replaced_and_kept_apart() {
    let mut line = Document::with_text("ab");
    line.mark(None, "に", None);
    line.mark(None, "日本", Some(0..1));
    assert_eq!((line.text(), line.marked_text()), ("ab日本", "日本"));
    assert_eq!(line.selected(), 2..3);
    line.insert(None, "日本");
    assert_eq!((line.text(), line.marked()), ("ab日本", None));
}

#[test]
fn an_edit_inside_marked_text_keeps_the_rest_marked() {
    let mut line = Document::default();
    line.mark(None, "か😀変", None);
    assert!(line.edit_marked(&(1..3), ""));
    assert_eq!(line.marked_text(), "か変");
    assert!(!line.edit_marked(&(0..2), "x"), "the whole is not a part");
}

#[test]
fn offsets_never_split_a_character() {
    let mut line = Document::with_text("a😀b");
    line.select(2..2);
    assert_eq!(line.selected(), 1..1);
    line.step(false, Step::Char, false);
    assert_eq!(line.selected(), 3..3);
    assert!(line.delete(true, Step::Char));
    assert_eq!(line.text(), "ab");
}

#[test]
fn words_and_lines() {
    let mut line = Document::with_text("git push  origin");
    line.delete(true, Step::Word);
    assert_eq!(line.text(), "git push  ");
    line.delete(true, Step::Word);
    assert_eq!(line.text(), "git ");
    line.step(true, Step::Line, true);
    assert_eq!(line.selected_text(), Some("git "));
}

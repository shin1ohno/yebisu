use super::{cut, runs_on};

#[test]
fn a_row_is_cut_at_its_bars() {
    let (bars, cells) = cut("│ 項目 │ a | b");
    assert_eq!(bars, [0, 7, 11]);
    assert_eq!(cells, ["", " 項目 ", " a ", " b"]);
}

#[test]
fn a_word_that_had_room_begins_a_new_text() {
    assert!(runs_on(" finds a phrase that  ", " runs over ", 22));
    assert!(!runs_on(" finds a phrase       ", " of ", 22));
    assert!(runs_on(" すべて保存 ", " しました ", 12));
    assert!(!runs_on(" すべて保存 ", "          ", 12));
    assert!(!runs_on(" ok ", " passed ", 4));
}

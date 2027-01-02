//! What kind of question is told. The setting: `settings_sheet/tests/measure.rs`;
//! against hosts: `ux_lab/measured.rs`.
use super::*;

#[test]
fn a_question_wants_a_yes_a_choice_or_words() {
    let words = Ask::default();
    assert_eq!(kind(&words, false), Kind::Write);
    let mut hidden = Ask::default();
    hidden.hidden = true;
    assert_eq!(kind(&hidden, false), Kind::Unknown);
    let screen = ["Which store?", "❯ 1. SQLite", "  2. Postgres"];
    let screen: Vec<String> = screen.map(String::from).into();
    let choice = crate::core::ask::parse_screen(&screen, 80);
    assert_eq!(choice.choices.len(), 2, "{choice:?}");
    assert_eq!(kind(&choice, false), Kind::Choose);
    assert_eq!(kind(&choice, true), Kind::Allow);
}

//! The answer to one question is no answer to another one.

use super::*;

#[test]
fn an_answer_belongs_to_its_question() {
    let mut clean = Clean::default();
    let asked = key(Question::Page, 0x1234_5678_9abc_def0, 7);
    assert!(!clean.has(asked));
    clean.add(asked);
    assert!(clean.has(asked));
    for other in [
        key(Question::Line, 0x1234_5678_9abc_def0, 7),
        key(Question::Page, 0x1234_5678_9abc_def0, 8),
        key(Question::Page, 0x1234_5678_9abc_def1, 7),
    ] {
        assert!(!clean.has(other));
    }
}

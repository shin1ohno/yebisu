use super::*;
use crate::index::tests::some;

fn query(typed: &str) -> Query {
    some(Query::new(typed))
}

#[test]
fn blanks_and_frames_are_no_query() {
    for typed in ["", " \n", "│ ─ ", "> |", "\u{301}"] {
        assert!(Query::new(typed).is_none(), "{typed:?}");
    }
    assert!(query("ab c").extends(&query("B C")) && query("a > b").extends(&query("ab")));
    assert!(!query("ab").extends(&query("abc")));
    assert!(query("* ab").extends(&query("a")) && query("* ab").extends(&query("b")));
    assert!(!query("* ab").extends(&query("*a")) && query("* ").extends(&query("*")));
    assert!(query("a > b").has_signs() && !query("a b").has_signs());
}

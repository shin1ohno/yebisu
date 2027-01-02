//! The documents' names (docs/answer-deck.md, "Documents").
use super::*;

#[test]
fn names_round_trip_and_others_are_not_the_decks() {
    assert_eq!(slot_name(7), "yebisu-ask-07");
    assert_eq!(recommendation_name(63), "yebisu-ask-63-r");
    for slot in 0..SLOTS {
        assert_eq!(parse_name(&slot_name(slot)), Some(Name::Slot(slot)));
        assert_eq!(
            parse_name(&recommendation_name(slot)),
            Some(Name::Recommendation(slot))
        );
    }
    for other in [
        "yebisu-ask",
        "herdr-app",
        "yebisu-ask-",
        "yebisu-ask-7",
        "yebisu-ask-007",
        "yebisu-ask-64",
        "yebisu-ask-+7",
        "yebisu-ask-07-x",
        "yebisu-asks",
    ] {
        assert_eq!(parse_name(other), None, "{other}");
    }
}

//! The end never says more than was seen.
use super::title;

#[test]
fn nothing_waits_is_said_only_when_everything_was_seen() {
    assert_eq!(title(0, 0, 0), "No question is waiting.");
    assert_eq!(title(0, 5, 0), "All questions are answered.");
    for (answered, gaps) in [(0, 1), (3, 1), (3, 9)] {
        let said = title(0, answered, gaps);
        assert!(said.contains("on the hosts that were read"), "{said}");
    }
    assert_eq!(title(2, 5, 1), "2 new questions");
}

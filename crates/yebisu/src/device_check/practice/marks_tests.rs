use super::*;

#[test]
fn only_a_whole_word_is_one() {
    assert_eq!(
        words(&format!("x {} y {}", line("h1/p1"), line("終わり"))),
        ["h1/p1", "終わり"]
    );
    for cut in ["【h1/p", "h1/p1】", "【】", "h1/p1", ""] {
        assert_eq!(words(cut), Vec::<&str>::new(), "{cut}");
    }
    // One cut short by the next still leaves that one.
    assert_eq!(words("【h1/p【h1/p2】"), ["h1/p2"]);
}

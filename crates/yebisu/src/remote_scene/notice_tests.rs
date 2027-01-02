use super::*;

#[test]
fn texts_of_the_host_are_cleaned_and_cut() {
    assert_eq!(shortened("  a\u{1b}[31m\nb\u{7} "), "a [31m b");
    assert_eq!(shortened("\u{0}\u{1b}\n"), "");
    assert_eq!(shortened("a\u{202e}b\u{3164}c"), "a b c");
    let exact = "あ".repeat(MAX_TEXT);
    assert_eq!(shortened(&exact), exact);
    let long = shortened(&"あ".repeat(MAX_TEXT + 1));
    assert_eq!(long.chars().count(), MAX_TEXT + 1);
    assert!(long.ends_with("あ…"));
}

/// Where the host's words begin, and that no others come before them.
#[test]
fn a_text_among_the_notices_begins_with_the_hosts_name() {
    assert_eq!(said_by("a mini", "Build:\n done"), "a mini: Build:  done");
    let long = said_by("a mini", &"b".repeat(MAX_TEXT * 2));
    assert!(long.starts_with("a mini: b") && long.ends_with('…'));
}

fn link(address: Address) -> Question {
    Question::OpenUrl {
        address,
        is_wanted: false,
    }
}

#[test]
fn only_so_many_questions_wait() {
    let mut notice = Notice::default();
    assert!(!notice.asks());
    for number in 0..MAX_QUESTIONS {
        let text = format!("https://example.com/{number}");
        let address = Address::new(&text).map(link);
        assert!(address.is_some_and(|question| notice.ask(question).is_ok()));
    }
    let more = Address::new("https://example.com/one-more").map(link);
    assert!(more.is_some_and(|question| notice.ask(question).is_err()));
    assert_eq!(notice.questions.len(), MAX_QUESTIONS);
    // A link can be opened after its connection has gone.
    assert!(!notice.forget_closed(true));
    assert!(notice.asks());
}

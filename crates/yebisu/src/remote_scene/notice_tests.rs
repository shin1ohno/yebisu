use super::*;

#[test]
fn texts_of_the_host_are_cleaned_and_cut() {
    assert_eq!(shortened("  a\u{1b}[31m\nb\u{7} "), "a [31m b");
    assert_eq!(shortened("\u{0}\u{1b}\n"), "");
    assert_eq!(shortened("a\u{202e}b"), "a b");
    let exact = "あ".repeat(MAX_TEXT);
    assert_eq!(shortened(&exact), exact);
    let long = shortened(&"あ".repeat(MAX_TEXT + 1));
    assert_eq!(long.chars().count(), MAX_TEXT + 1);
    assert!(long.ends_with("あ…"));
}

#[test]
fn only_plain_https_links_are_offered() {
    for url in ["https://example.com", "https://example.com/a?b=c#d"] {
        assert!(is_web(url), "{url}");
    }
    for url in [
        "",
        "https://",
        "http://example.com",
        "HTTPS://example.com",
        " https://example.com",
        "https://example.com/\u{202e}moc.live",
        "https://exam\u{200b}ple.com",
        "https://example.com/a b",
        "javascript:alert(1)//https://",
        "herdr://open",
    ] {
        assert!(!is_web(url), "{url}");
    }
}

#[test]
fn only_so_many_questions_wait() {
    let mut notice = Notice::default();
    assert!(!notice.asks());
    for number in 0..MAX_QUESTIONS {
        let url = format!("https://example.com/{number}");
        assert!(notice.ask(Question::OpenUrl { url }).is_ok());
    }
    let url = "https://example.com/one-more".to_owned();
    assert!(notice.ask(Question::OpenUrl { url }).is_err());
    assert_eq!(notice.questions.len(), MAX_QUESTIONS);
    // A link can be opened after its connection has gone.
    notice.forget_closed();
    assert!(notice.asks());
}

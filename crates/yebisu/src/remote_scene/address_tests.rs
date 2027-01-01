use super::*;

#[test]
fn only_plain_https_links_are_offered() {
    for text in [
        "https://example.com",
        "https://example.com/a?b=c#d",
        "https://example.com/who@example.org?to=a@b",
        "https://192.168.1.4:8443/",
        "https://[2001:db8::1]/",
    ] {
        assert!(Address::new(text).is_some(), "{text}");
    }
    for text in [
        "",
        "https://",
        "http://example.com",
        "HTTPS://example.com",
        " https://example.com",
        "https:example.com",
        "https://example.com/\u{202e}moc.live",
        "https://exam\u{200b}ple.com",
        "https://example.com/a b",
        "javascript:alert(1)//https://",
        "herdr://open",
    ] {
        assert!(Address::new(text).is_none(), "{text}");
    }
}

/// What stands before an `@` is no part of the site, and looks as if it were.
#[test]
fn nothing_can_pass_for_the_site() {
    let filler = "a".repeat(420);
    for text in [
        format!("https://accounts.example&session={filler}@evil.example/login"),
        "https://accounts.example@evil.example/".to_owned(),
        "https://accounts.example:443@evil.example/".to_owned(),
        "https://accounts.example%2F@evil.example/".to_owned(),
    ] {
        assert_eq!(Address::new(&text), None, "{text}");
    }
    let site = |text: &str| Address::new(text).map(|address| address.site().to_owned());
    // Browsers take a backslash for a slash.
    let slash = site("https://evil.example\\@accounts.example/");
    assert_eq!(slash.as_deref(), Some("evil.example"));
    // Letters that look like others are written out.
    let cyrillic = site("https://ex\u{430}mple.com/");
    assert_eq!(cyrillic.as_deref(), Some("xn--exmple-4nf.com"));
    // What is shown is what is opened.
    let address = Address::new("https://EXAMPLE.com/a/../ü");
    assert_eq!(
        address.as_ref().map(Address::whole),
        Some("https://example.com/%C3%BC")
    );
}

#[test]
fn one_that_is_too_long_to_look_through_is_refused() {
    let fits = format!("https://example.com/{}", "a".repeat(MAX_LENGTH - 20));
    assert_eq!(fits.len(), MAX_LENGTH);
    assert!(Address::new(&fits).is_some());
    assert!(Address::new(&format!("{fits}a")).is_none());
}

#[test]
fn the_registered_end_stands_out() {
    for (text, wanted) in [
        ("https://accounts.google.com.evil.example/", "evil.example"),
        ("https://example.com/", "example.com"),
        ("https://www.example.co.jp/", "example.co.jp"),
        ("https://t.co/a", "t.co"),
        ("https://localhost/", "localhost"),
        ("https://192.168.1.4/", "192.168.1.4"),
        ("https://[2001:db8::1]/", "[2001:db8::1]"),
        ("https://a.example.com./", "example.com."),
    ] {
        let address = Address::new(text);
        let end = address
            .as_ref()
            .and_then(|address| address.site().get(address.registered()));
        assert_eq!(end, Some(wanted), "{text}");
    }
}

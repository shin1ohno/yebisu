//! A bare file name with a line and column after it is a file on the host,
//! not a link with the scheme `main.rs` (#1359).
use super::{Refusal, Target, at, surface, write, write_as};

fn text(text: &str) -> Option<Target> {
    let mut s = surface();
    write(&mut s, 0, 0, &format!("see {text} now"));
    at(&s, 5, 0).map(|link| link.target)
}

fn hyperlink(destination: &str) -> Option<Target> {
    let mut s = surface();
    s.frame.hyperlinks = vec![destination.into()];
    write_as(&mut s, 0, 0, "click here", Some(0), false);
    at(&s, 1, 0).map(|link| link.target)
}

#[test]
fn issue_1359_a_file_name_with_its_line_and_column_is_a_path() {
    let path = Some(Target::Refused(Refusal::Path));
    for name in ["main.rs:12:5", "main.rs:12", "a-b.test.ts:1:1"] {
        assert_eq!(hyperlink(name), path, "{name} as a hyperlink");
        assert_eq!(text(name), path, "{name} as text");
    }
    // As a compiler prints it, with a colon before the message.
    assert_eq!(text("main.rs:12:5:"), path);
}

#[test]
fn issue_1359_schemes_hosts_and_words_keep_their_meaning() {
    let scheme = |name: &str| Some(Target::Refused(Refusal::Scheme(name.into())));
    assert_eq!(hyperlink("mailto:a@example.com"), scheme("mailto"));
    assert_eq!(text("mailto:a@example.com"), scheme("mailto"));
    assert_eq!(hyperlink("tel:12"), scheme("tel"));
    for word in ["a:b", "12:30", "example.com:443", "main.rs:", "1.2.3.4:80"] {
        assert_eq!(text(word), None, "{word}");
    }
}

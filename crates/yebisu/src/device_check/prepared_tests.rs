//! The prepared host's file, and a host of a test's own.
use super::*;
use std::cell::RefCell;

thread_local! {
    static PRETENDED: RefCell<Option<Prepared>> = const { RefCell::new(None) };
}

pub(super) fn pretended() -> Option<Prepared> {
    PRETENDED.with_borrow(Clone::clone)
}

/// The prepared host of this test.
pub(crate) fn pretend(host: Option<Prepared>) {
    PRETENDED.set(host);
}

/// The file as `host.sh` writes it, and every other file: an unfinished or an emptied
/// one is no host.
#[test]
fn only_a_whole_file_names_a_host() {
    let whole = r#"{"x1": "me@192.168.1.9:4722", "x2": "me@192.168.1.9:4723",
        "x1_key": "SHA256:a", "x2_key": "SHA256:b", "path": "/tmp/yb/a b  c-d.json"}"#;
    let host = Prepared::parse(whole).unwrap_or_else(|| panic!("no host"));
    assert_eq!(host.path, "/tmp/yb/a b  c-d.json");
    for other in ["{}", "", &whole[..60], &whole.replace("x2_key", "y")] {
        assert_eq!(Prepared::parse(other), None, "{other}");
    }
    pretend(Some(host));
    assert_eq!(name("me@192.168.1.9:4722"), Some("x1"));
    assert_eq!(name("me@192.168.1.9:4723"), Some("x2"));
    assert_eq!(name("me@192.168.1.9"), None, "another port is another host");
    assert_eq!(address("x2").as_deref(), Some("me@192.168.1.9:4723"));
    assert_eq!(address("h1"), None);
    assert_eq!(named("h1@practice.invalid"), Some("h1"));
    for private in ["192.168.1.9", "me@192.168.1.9:4722"] {
        assert!(names().contains(&private.to_owned()), "{private}");
    }
    pretend(None);
    assert_eq!(named("me@192.168.1.9:4722"), None);
    assert!(names().is_empty());
}

use super::*;

/// Git and gh name the same thing in more than one way.
#[test]
fn names_of_one_commit_and_one_request() {
    assert_eq!(commit_key("1a2b3c4"), commit_key("1a2b3c4d5e6f"));
    assert_ne!(commit_key("1a2b3c4"), commit_key("1a2b3c5"));
    let request = "https://github.com/a/b/pull/12";
    assert_eq!(request_key(request), request_key("a/b#12"));
    assert_eq!(request_key(request), request_key("https://github.com/A/B/pull/12"));
    assert_ne!(request_key(request), request_key("a/b#1"));
    assert_ne!(request_key(request), request_key("a/c#12"));
    assert_eq!(
        request_key("https://gitlab.example.com/g/a/b/-/merge_requests/7"),
        "a/b#7"
    );
}

use super::*;

/// Git and gh name the same thing in more than one way.
#[test]
fn names_of_one_commit_and_one_request() {
    assert_eq!(commit_key("1a2b3c4"), commit_key("1a2b3c4d5e6f"));
    assert_ne!(commit_key("1a2b3c4"), commit_key("1a2b3c5"));
    let request = "https://github.com/a/b/pull/12";
    assert_eq!(request_key(request), request_key("a/b#12"));
    assert_eq!(
        request_key(request),
        request_key("https://github.com/A/B/pull/12")
    );
    assert_ne!(request_key(request), request_key("a/b#1"));
    assert_ne!(request_key(request), request_key("a/c#12"));
    assert_eq!(
        request_key("https://gitlab.example.com/g/a/b/-/merge_requests/7"),
        "a/b#7"
    );
}

/// Claude Code says `Created PR #89`, and the agent gives its address later.
#[test]
fn a_request_by_its_number_alone() {
    let mut requests = Requests::default();
    assert_eq!(requests.add("#89"), (0, true));
    assert_eq!(requests.add("https://github.com/a/b/pull/89"), (0, false));
    assert_eq!(requests.add("a/b#89"), (0, false));
    assert_eq!(requests.add("#89"), (0, false));
    // Two projects can have the same number once their names are known.
    assert_eq!(requests.add("a/c#89"), (1, true));
    assert_eq!(requests.add("#90"), (2, true));
    assert_eq!(requests.names, ["a/b#89", "a/c#89", "#90"]);
}

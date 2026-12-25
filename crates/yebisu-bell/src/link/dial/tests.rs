use super::*;

#[test]
fn an_address_is_taken_apart_or_refused() {
    for (url, expected) in [
        ("https://10.0.0.1:7444", Some(("10.0.0.1", 7444))),
        ("https://[fd7a::1]:7444", Some(("fd7a::1", 7444))),
        ("https://box.local:7444", Some(("box.local", 7444))),
        ("http://10.0.0.1:7444", None),
        ("https://10.0.0.1", None),
        ("https://10.0.0.1:0", None),
        ("https://10.0.0.1:99999", None),
        ("https://:7444", None),
        ("https://a@b:7444", None),
        ("https://a/b:7444", None),
        ("https://a\r\nX:7444", None),
    ] {
        assert_eq!(target(url), expected, "{url}");
    }
}

#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn a_number_and_a_word_are_different_names() {
    let number = Id::new(&json!(1)).unwrap();
    assert_ne!(number, Id::new(&json!("1")).unwrap());
    assert_ne!(number, Id::new(&json!(-1)).unwrap());
    assert_eq!(number, Id::new(&json!(1)).unwrap());
}

/// An answer with a name that was changed on the way would reach nobody, or
/// somebody else.
#[test]
fn unusual_names_are_not_used() {
    for name in [
        json!(null),
        json!(1.5),
        json!(true),
        json!([1]),
        json!({"a": 1}),
        json!("x".repeat(MAX_ID + 1)),
    ] {
        assert!(Id::new(&name).is_none(), "{name}");
    }
    let odd = json!("quote \" and \u{1F600} and \n");
    let id = Id::new(&odd).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&id.0).unwrap(), odd);
}

#[test]
fn messages_are_told_apart_by_their_members() {
    let is = |text: &str| match parse(text.as_bytes()) {
        Some(Incoming::Request { .. }) => "request",
        Some(Incoming::Notice { .. }) => "notice",
        Some(Incoming::Reply {
            result: Some(_), ..
        }) => "reply",
        Some(Incoming::Reply { result: None, .. }) => "refusal",
        Some(Incoming::Ping(_)) => "ping",
        None => "nothing",
    };
    assert_eq!(is(r#"{"method":"a/b","id":0,"params":{}}"#), "request");
    assert_eq!(is(r#"{"method":"a/b","params":{}}"#), "notice");
    assert_eq!(is(r#"{"method":"a/b"}"#), "notice");
    assert_eq!(is(r#"{"id":7,"result":{}}"#), "reply");
    assert_eq!(is(r#"{"id":7,"error":{"code":-32600}}"#), "refusal");
    for other in [
        "",
        "{",
        "[]",
        "{}",
        r#"{"id":"not one of ours","result":{}}"#,
        r#"{"id":{"a":1},"method":"a/b"}"#,
    ] {
        assert_eq!(is(other), "nothing", "{other}");
    }
    let deep = format!(r#"{{"method":"a","params":{}"#, "[".repeat(10_000));
    assert_eq!(is(&deep), "nothing");
}

//! Identifiers: one spelling each, and never one kind in place of another.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use yebisu_bell_core::{
    Error,
    id::{DeviceId, HostId, PushId, QuestionId},
};

const TEXT: &str = "00ff10a5c3e1b2d4f6978809abcdef01";

#[test]
fn hex_goes_both_ways() {
    let id = QuestionId::parse(TEXT).unwrap();
    assert_eq!(id.to_string(), TEXT);
    assert_eq!(id.as_bytes()[..4], [0x00, 0xff, 0x10, 0xa5]);
    assert_eq!(QuestionId::from_bytes(*id.as_bytes()), id);
    let json = serde_json::to_string(&id).unwrap();
    assert_eq!(json, format!("\"{TEXT}\""));
    assert_eq!(serde_json::from_str::<QuestionId>(&json).unwrap(), id);
}

/// Two spellings of one identifier would defeat every comparison of text.
#[test]
fn any_other_spelling_is_refused() {
    let upper = TEXT.to_uppercase();
    let spaced = format!(" {TEXT}");
    let long = format!("{TEXT}00");
    let wide = format!("{}１", &TEXT[..29]);
    for text in [
        "",
        "0",
        &TEXT[..30],
        &TEXT[..31],
        &upper,
        &spaced,
        &long,
        &wide,
        "0x0ff10a5c3e1b2d4f6978809abcdef01",
        "+0ff10a5c3e1b2d4f6978809abcdef01",
        "g0ff10a5c3e1b2d4f6978809abcdef01",
    ] {
        assert_eq!(
            QuestionId::parse(text),
            Err(Error::Identifier("question")),
            "{text:?}"
        );
    }
    for json in ["null", "0", "[0]", "{}", "\"00\""] {
        assert!(serde_json::from_str::<QuestionId>(json).is_err());
    }
}

#[test]
fn lengths_differ_by_kind() {
    assert!(HostId::parse(TEXT).is_err());
    assert!(HostId::parse(&TEXT.repeat(2)).is_ok());
    assert!(DeviceId::parse(&TEXT.repeat(2)).is_err());
}

/// Apple accepts `apns-id` only in this form.
#[test]
fn a_push_has_the_form_of_a_uuid() {
    let push = PushId::parse(TEXT).unwrap();
    assert_eq!(push.uuid(), "00ff10a5-c3e1-b2d4-f697-8809abcdef01");
}

/// Logs show enough to compare, not the whole identifier.
#[test]
fn debug_is_short() {
    let id = QuestionId::parse(TEXT).unwrap();
    assert_eq!(format!("{id:?}"), "question(00ff10a5)");
}

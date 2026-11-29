//! The message names the P12 trace records.
use super::ClientMessage;

/// The variant name of a client message for the P12 trace. The message is
/// untrusted daemon data, so only serde's externally tagged variant name is
/// kept, and only when it is a plain identifier.
pub(super) fn client_message_kind(message: &ClientMessage) -> String {
    serde_json::to_value(message).map_or_else(|_| UNCLASSIFIED.to_owned(), message_kind)
}
const UNCLASSIFIED: &str = "unclassified";
/// The variant name in a serialized message: a unit variant's string, or the
/// one key of a data variant's object.
pub(super) fn message_kind(value: serde_json::Value) -> String {
    let name = match value {
        serde_json::Value::String(name) => Some(name),
        serde_json::Value::Object(object) if object.len() == 1 => object.keys().next().cloned(),
        _ => None,
    };
    name.filter(|name| {
        let mut chars = name.chars();
        name.len() <= 64
            && chars
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic())
            && chars.all(|rest| rest.is_ascii_alphanumeric())
    })
    .unwrap_or_else(|| UNCLASSIFIED.to_owned())
}

//! App zoom in the settings file, as a percentage. A missing key, or a value
//! this build does not offer, loads 100% and never fails the file; 100% is
//! not written.
use crate::text_scale::TextScale;
use serde_json::{Map, Value};

const KEY: &str = "text_scale_percent";

pub(super) fn load(document: &Value) -> TextScale {
    document
        .get(KEY)
        .and_then(Value::as_u64)
        .and_then(TextScale::from_percent)
        .unwrap_or_default()
}

pub(super) fn save(document: &mut Map<String, Value>, scale: TextScale) {
    if scale == TextScale::default() {
        document.remove(KEY);
    } else {
        document.insert(KEY.to_owned(), Value::from(scale.percent()));
    }
}

#[cfg(test)]
#[path = "text_scale_tests.rs"]
mod tests;

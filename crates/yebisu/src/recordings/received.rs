//! A report as its host sent it or as it was kept here, read by a version that
//! may be older or newer than the recorder that made it.
use serde_json::{Map, Value, from_value};
use yebisu_recall::{
    model::GapCause,
    report::{Beside, FullReport, Report},
};

/// What of it this version knows; `None` when its rows do not read. Whatever is
/// not in the answer is not kept either: nobody here could take a forgotten
/// terminal out of it.
pub(super) fn read(mut report: Value) -> Option<FullReport> {
    let missing = report.get_mut("missing").and_then(Value::as_array_mut);
    let causes = missing.into_iter().flatten();
    for cause in causes.filter_map(|one| one.get_mut("cause")) {
        // The gap is told all the same.
        if from_value::<GapCause>(cause.clone()).is_err() {
            *cause = serde_json::to_value(GapCause::Unexplained).ok()?;
        }
    }
    let beside = from_value(report.clone()).unwrap_or_else(|_| readable(&report));
    let report = from_value::<Report>(report).ok()?;
    Some(FullReport { report, beside })
}

/// The lists beside the rows that read, when one of them does not.
fn readable(report: &Value) -> Beside {
    let mut all = Beside::default();
    for (name, list) in report.as_object().into_iter().flatten() {
        let one = Map::from_iter([(name.clone(), list.clone())]);
        if let Ok(one) = from_value(Value::Object(one)) {
            all.join(one);
        }
    }
    all
}

/// The same from the bytes of a file.
pub(super) fn from_slice(json: &[u8]) -> Option<FullReport> {
    read(serde_json::from_slice(json).ok()?)
}

#[cfg(test)]
#[path = "received_tests.rs"]
mod tests;

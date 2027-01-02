//! Settings › Sidebar: Measure, off by default. While it is on the app writes
//! down when and where it was touched and when agents waited, and no text
//! (`crate::measure`). Stored with the other two-way choices
//! (`input_options::FIELDS`) as `"measure": "on"`; off is not written. A launch
//! with it on begins another file, for a mark at the upper edge says that it
//! is on, and nobody has to remember.
use super::input_options::Field;

/// The stored choice: `off` is the default and is not written.
pub(crate) const MEASURE: Field = Field {
    key: "measure",
    off: "off",
    on: "on",
    default: false,
    get: |values| values.measure,
    set: |values, on| values.measure = on,
};

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;

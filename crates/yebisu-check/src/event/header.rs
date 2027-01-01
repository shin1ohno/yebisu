//! What holds for one attempt as a whole.
use super::Kind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The conditions of an attempt, as the app found them when the owner's turn
/// began. What the app could not read is missing, never guessed. No name or
/// address of a saved host and no name of the device is in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Header {
    /// The wall clock where the iPad is (`2027-01-02T09:30:00+09:00`).
    pub date: String,
    /// The commit of the build, and of herdr-uikit in it.
    pub commit: String,
    pub sdk: String,
    /// The practice host on the screen, `saved` for one of the owner's, `none`
    /// without a terminal.
    pub host: String,
    /// What the connected practice host is, from its own greeting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<u32>,
    /// Herdr's prefix in force for that host, and whether it comes from the
    /// `host`'s own configuration or is the `default`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix_from: Option<String>,
    /// A hardware keyboard is attached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardware: Option<bool>,
    /// The input language as iPadOS names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// What typing does to a selection: `clear` or `keep`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
    /// Whether every key is reported, as the app has it and as the practice
    /// host set it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report_all: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_report_all: Option<bool>,
    /// Text was composed in this process before.
    pub composed: bool,
    /// The pane that has the focus, as it was laid out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane: Option<PaneSize>,
    /// Rows of that pane with something on them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filled: Option<u16>,
    /// The options in force, by their names in the settings file.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, Value>,
}

/// A pane in cells and in points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaneSize {
    pub columns: u16,
    pub rows: u16,
    pub w: f32,
    pub h: f32,
}

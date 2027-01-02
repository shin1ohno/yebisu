//! What a later gesture may ask about an earlier one.
use crate::checks::{Fact, Pattern};
use serde::{Deserialize, Serialize};

/// Something of this gesture that a later one reads as the fact
/// `{"kept": "GESTURE/NAME"}`. The last attempt counts that left something: one that was
/// skipped, or that the app could not arrange, takes nothing back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keep {
    pub name: String,
    pub what: Keepable,
    /// A fact as it was right before the last time this happened; without it, as
    /// the gesture left it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Pattern>,
    /// Once this happened, in this gesture or a later one, it holds no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Pattern>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keepable {
    Fact(Fact),
    /// The owner's answer, by the choice's id.
    Question(String),
    /// What the gesture says about the item: `pass`, `fail` or `open`.
    Item(String),
}

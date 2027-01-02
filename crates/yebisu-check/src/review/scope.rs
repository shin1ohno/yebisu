//! Which items a record item is about, by platform. `scopes.json` is written by
//! `scripts/device_check/scopes.py` from the inventory and the proof plans: an
//! item that points at another stands for it, and one that a machine proves, the
//! Mac settles or the owner withdrew is left to `status.py`.
use crate::{Result, result::Environment};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

const TEXT: &str = include_str!("../../scopes.json");

/// What a section wants besides a result for each of its items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    #[default]
    None,
    /// The result was there before the next gesture began, and a failure has a
    /// picture.
    InOrder,
    /// What was not seen has its reason too.
    Reasons,
    /// These were not passed unless iPadOS played along.
    Unproduced,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub rule: Rule,
    /// Every item that the session asks for.
    #[serde(default)]
    pub whole_session: bool,
    #[serde(default)]
    pub ipad: Vec<String>,
    #[serde(default)]
    pub mac: Vec<String>,
}

impl Scope {
    /// The items whose results a session on this platform has.
    pub(super) fn on(&self, environment: Environment) -> Option<&[String]> {
        match environment {
            Environment::Device => Some(&self.ipad),
            Environment::Mac => Some(&self.mac),
            _ => None,
        }
    }
}

/// Every record item with what it is about.
pub fn all() -> Result<&'static BTreeMap<String, Scope>> {
    static ALL: OnceLock<BTreeMap<String, Scope>> = OnceLock::new();
    if let Some(all) = ALL.get() {
        return Ok(all);
    }
    let read = serde_json::from_str(TEXT)?;
    Ok(ALL.get_or_init(|| read))
}

pub(super) fn knows(item: &str) -> bool {
    all().is_ok_and(|all| all.contains_key(item))
}

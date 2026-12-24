//! What a session leaves behind for every item.
use crate::catalog::Source;
use serde::{Deserialize, Serialize};

/// Where a result was produced. An item about a hand accepts `Device` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    Device,
    /// The iPad app on a Mac; counts for Mac items only.
    Mac,
    Simulator,
    HostTest,
    Browser,
}

impl Environment {
    /// Whether a claim settled here is evidence at all (docs/device-session.md,
    /// rule 1).
    pub fn proves(self, _source: Source) -> bool {
        matches!(self, Self::Device | Self::Mac)
    }
}

/// The build and device a result belongs to. No name, serial or UDID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub commit: String,
    pub version: String,
    /// The model name, such as `iPad16,6`.
    pub model: String,
    pub os: String,
    pub environment: Environment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Fail,
    /// The gesture ended before the record showed the claim either way.
    NotObserved,
    /// The owner said it cannot be done now.
    NotPossible,
}

/// One claim's result in one attempt of a gesture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimResult {
    pub items: Vec<String>,
    pub gesture: String,
    pub attempt: u32,
    pub say: String,
    pub source: Source,
    pub status: Status,
    /// The failure, or the owner's reason.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// Events that show a failure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<u64>,
    /// First and last event of the attempt.
    pub events: (u64, u64),
    pub ms: u64,
}

/// An item's standing after a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemResult {
    pub item: String,
    pub status: Status,
    pub gestures: Vec<String>,
    /// Attempts that failed before the counted one.
    pub earlier_failures: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// The items' standing: the last attempt of each gesture counts, and an item
/// passes only when every claim that names it passed.
pub fn items(claims: &[ClaimResult]) -> Vec<ItemResult> {
    let mut found: Vec<ItemResult> = Vec::new();
    for claim in claims {
        let last = claims
            .iter()
            .filter(|other| other.gesture == claim.gesture)
            .map(|other| other.attempt)
            .max()
            .unwrap_or(claim.attempt);
        for item in &claim.items {
            let at = found.iter().position(|result| result.item == *item);
            let index = at.unwrap_or_else(|| {
                found.push(ItemResult {
                    item: item.clone(),
                    status: Status::Pass,
                    gestures: Vec::new(),
                    earlier_failures: 0,
                    why: String::new(),
                });
                found.len() - 1
            });
            let Some(result) = found.get_mut(index) else {
                continue;
            };
            if claim.attempt < last {
                result.earlier_failures += u32::from(claim.status == Status::Fail);
                continue;
            }
            if !result.gestures.contains(&claim.gesture) {
                result.gestures.push(claim.gesture.clone());
            }
            if worse(claim.status, result.status) {
                result.status = claim.status;
                result.why.clone_from(&claim.why);
            }
        }
    }
    found
}

fn rank(status: Status) -> u8 {
    match status {
        Status::Pass => 0,
        Status::NotPossible => 1,
        Status::NotObserved => 2,
        Status::Fail => 3,
    }
}

fn worse(new: Status, old: Status) -> bool {
    rank(new) > rank(old)
}

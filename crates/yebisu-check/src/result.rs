//! What a session leaves behind for every item.
use crate::{
    catalog::{Catalog, Source},
    checks::Note,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
    /// Whether a claim about the iPad settled here is evidence at all
    /// (docs/device-session.md, rule 1). The app on a Mac has another keyboard,
    /// another input method and no touch, so it proves Mac items only.
    pub fn proves(self, _source: Source) -> bool {
        self == Self::Device
    }
    /// The same for an item about the app on a Mac.
    pub fn proves_mac(self) -> bool {
        self == Self::Mac
    }
}

/// The build and device a result belongs to. No name, serial or UDID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub commit: String,
    /// The version the system shows, with the number of the bundle.
    pub version: String,
    /// The commits of herdr-uikit and of the Herdr fork in it, from the lock
    /// file it was built with. A record from before they were kept has none.
    #[serde(default)]
    pub sdk: String,
    #[serde(default)]
    pub fork: String,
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
    /// The gesture whose place it takes where that one decided nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead_of: Option<String>,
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
    /// What the claim had written down. Such a pass says that the value was
    /// recorded, not that it is a good one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
}

/// `results.json` as it is read back. What the app keeps beside it for its next
/// launch is left out.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Kept {
    pub build: Build,
    /// The start in UTC, which names the session's directory.
    pub session: String,
    /// The same moment where the iPad is, with its offset.
    #[serde(default)]
    pub started: String,
    pub finished: bool,
    pub claims: Vec<ClaimResult>,
    pub items: Vec<ItemResult>,
}

/// Why a claim has no result: the session ended before its gesture.
pub const NOT_REACHED: &str = "not reached";

/// A result for every claim of the gestures that have none. It is made by the
/// claim and not by the item: an item that another gesture settled as well
/// passed only half of what it asks for.
pub fn not_reached(catalog: &Catalog, claims: &[ClaimResult], ms: u64) -> Vec<ClaimResult> {
    let reached = |id: &str| claims.iter().any(|claim| claim.gesture == id);
    catalog
        .gestures
        .iter()
        .filter(|gesture| !reached(&gesture.id))
        .flat_map(|gesture| {
            gesture.claims.iter().map(|claim| ClaimResult {
                items: claim.items.clone(),
                gesture: gesture.id.clone(),
                instead_of: claim.instead_of.clone(),
                // No attempt was made.
                attempt: 0,
                say: claim.say.clone(),
                source: claim.source,
                status: Status::NotObserved,
                why: NOT_REACHED.to_owned(),
                at: Vec::new(),
                events: (0, 0),
                ms,
                notes: Vec::new(),
            })
        })
        .collect()
}

/// The same for a session that is not over: an item that a gesture ahead names
/// too has not passed yet. Items nobody came to are left out.
pub fn items_so_far(catalog: &Catalog, claims: &[ClaimResult]) -> Vec<ItemResult> {
    let mut all = claims.to_vec();
    all.extend(not_reached(catalog, claims, 0));
    let begun = |item: &ItemResult| claims.iter().any(|claim| claim.items.contains(&item.item));
    items(&all).into_iter().filter(begun).collect()
}

/// The failures that no later attempt took back, oldest first: why an item of
/// [`items`] has failed.
pub fn failures(claims: &[ClaimResult]) -> Vec<&ClaimResult> {
    let counts = |failed: &ClaimResult, item: &String| {
        !claims.iter().any(|later| {
            later.gesture == failed.gesture
                && later.attempt > failed.attempt
                && matches!(later.status, Status::Pass | Status::Fail)
                && later.items.contains(item)
        })
    };
    claims
        .iter()
        .filter(|claim| claim.status == Status::Fail)
        .filter(|claim| claim.items.iter().any(|item| counts(claim, item)))
        .collect()
}

/// The items' standing. An attempt passes an item only when every claim of it
/// that names the item passed. Of a gesture's attempts the last one that
/// decided counts: an attempt that showed nothing does not take a failure
/// back. An item passes only when every gesture that names it passed it.
pub fn items(claims: &[ClaimResult]) -> Vec<ItemResult> {
    let mut order: Vec<&str> = Vec::new();
    let mut found: BTreeMap<&str, Vec<&ClaimResult>> = BTreeMap::new();
    for claim in claims {
        for item in &claim.items {
            let results = found.entry(item).or_default();
            if results.is_empty() {
                order.push(item);
            }
            results.push(claim);
        }
    }
    order
        .into_iter()
        .filter_map(|item| Some(standing(item, found.get(item)?)))
        .collect()
}

/// The items that `gesture` names and that its own attempts left without a pass, where
/// it still matters: not where another one decided in its place, or it stands only for
/// one that did.
pub fn left_open(gesture: &str, claims: &[ClaimResult]) -> Vec<ItemResult> {
    let named: BTreeSet<&String> = claims
        .iter()
        .filter(|claim| claim.gesture == gesture)
        .flat_map(|claim| &claim.items)
        .collect();
    let standing = |item: &String| {
        let about: Vec<&ClaimResult> = claims
            .iter()
            .filter(|claim| claim.items.contains(item))
            .collect();
        let mine: Vec<&ClaimResult> = that_count(&about)
            .into_iter()
            .filter(|claim| claim.gesture == gesture)
            .collect();
        (!mine.is_empty()).then(|| worst(item, &mine))
    };
    let all = named.into_iter().filter_map(standing);
    all.filter(|item| item.status != Status::Pass).collect()
}

/// Without the claims that another gesture took the place of: of two that stand for each
/// other the first choice counts if it decided, and otherwise the other one.
fn that_count<'a>(claims: &[&'a ClaimResult]) -> Vec<&'a ClaimResult> {
    let decided = |gesture: &str| {
        claims.iter().any(|claim| {
            claim.gesture == gesture && matches!(claim.status, Status::Pass | Status::Fail)
        })
    };
    let replaced = |claim: &ClaimResult| {
        let mut others = claims.iter().filter(|one| decided(&one.gesture));
        others.any(|one| one.instead_of.as_ref() == Some(&claim.gesture))
            && !decided(&claim.gesture)
    };
    let claims = claims.iter().copied();
    let counts = claims.filter(|claim| match &claim.instead_of {
        Some(first) => {
            let there = decided(first);
            !there && decided(&claim.gesture)
        }
        None => !replaced(claim),
    });
    counts.collect()
}

fn standing(item: &str, claims: &[&ClaimResult]) -> ItemResult {
    let counted = that_count(claims);
    // One that stands for a gesture which nobody came to, and decided nothing itself.
    worst(item, if counted.is_empty() { claims } else { &counted })
}

fn worst(item: &str, claims: &[&ClaimResult]) -> ItemResult {
    let mut result = ItemResult {
        item: item.to_owned(),
        status: Status::Pass,
        gestures: Vec::new(),
        earlier_failures: 0,
        why: String::new(),
        notes: Vec::new(),
    };
    for claim in claims {
        if result.gestures.contains(&claim.gesture) {
            continue;
        }
        result.gestures.push(claim.gesture.clone());
        // The worst claim of each attempt.
        let mut attempts: BTreeMap<u32, &ClaimResult> = BTreeMap::new();
        for other in claims.iter().filter(|c| c.gesture == claim.gesture) {
            let worst = attempts.entry(other.attempt).or_insert(other);
            if rank(other.status) > rank(worst.status) {
                *worst = other;
            }
        }
        let decided = |claim: &&&ClaimResult| matches!(claim.status, Status::Pass | Status::Fail);
        let Some(counted) = attempts
            .values()
            .rev()
            .find(decided)
            .or_else(|| attempts.values().next_back())
        else {
            continue;
        };
        let failed = attempts
            .range(..counted.attempt)
            .filter(|(_, claim)| claim.status == Status::Fail)
            .count();
        result.earlier_failures += u32::try_from(failed).unwrap_or(u32::MAX);
        let mine = claims
            .iter()
            .filter(|other| other.gesture == counted.gesture && other.attempt == counted.attempt);
        for note in mine.flat_map(|claim| &claim.notes) {
            if !result.notes.contains(note) {
                result.notes.push(note.clone());
            }
        }
        if rank(counted.status) > rank(result.status) {
            result.status = counted.status;
            result.why.clone_from(&counted.why);
        }
    }
    result
}

/// How far a status is from a pass.
fn rank(status: Status) -> u8 {
    match status {
        Status::Pass => 0,
        Status::NotPossible => 1,
        Status::NotObserved => 2,
        Status::Fail => 3,
    }
}

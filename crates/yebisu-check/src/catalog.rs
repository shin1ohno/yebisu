//! What the owner is asked to do, in order, and what each gesture settles.
//! `catalog/*.json` holds the text, a file for each stage; the owner reads
//! Japanese, so `title`, `steps`, `say`, `ask` and `label` are Japanese.
use crate::{
    Result,
    checks::{Check, Pattern},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod act;
mod shipped;
mod validate;

pub use act::{Act, FaultKind};

/// Nothing may arrive for this long before a gesture closes.
pub(crate) const QUIET_MS: u64 = 900;
/// Once the hand did its part, yebisu has this long to do its own. A guess until
/// the first real session shows how long the slowest right answer takes.
pub(crate) const SETTLE_MS: u64 = 4000;

/// Something the owner's hands must provide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Need {
    HardwareKeyboard,
    NoHardwareKeyboard,
    Trackpad,
    Pencil,
    JapaneseInput,
    /// A second input language with a conversion step.
    OtherInput,
    StageManager,
    /// The prepared disposable host (`scripts/device_check/host.sh`).
    Host,
    /// Another Apple device with the same account.
    UniversalClipboard,
    ExternalDisplay,
    /// The smaller iPad.
    IpadMini,
    /// A Mac that runs the iPad app.
    Mac,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub title: String,
    /// What the owner sets up once for the whole stage.
    pub setup: Vec<String>,
    #[serde(default)]
    pub needs: Vec<Need>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub when: Pattern,
    #[serde(default)]
    pub after_ms: u64,
    pub act: Act,
}

/// Whose evidence settles a claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The owner's hand, judged from the record.
    Hand,
    /// The owner's eye, for what the app cannot observe.
    Eye,
    /// The app alone on the device.
    Auto,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    /// Inventory ids this claim settles.
    pub items: Vec<String>,
    /// One line for the owner.
    pub say: String,
    pub source: Source,
    /// What has to be so for the claim to be about anything: the hand did this,
    /// iPadOS did that, this option is set. While one of them is not a pass the
    /// claim ends as not observed, whatever `checks` say. Once all of them are
    /// and nothing more happens, what is still missing is a failure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_if: Vec<Check>,
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    pub ask: String,
    pub choices: Vec<Choice>,
    /// Asked at this moment, while the owner still sees the thing; without it,
    /// all the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Pattern>,
    /// From here on an answer would be about something else. The next `when`
    /// asks anew, and then only the new answer counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds_until: Option<Pattern>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gesture {
    pub id: String,
    /// Left out in a stage's own file.
    #[serde(default)]
    pub stage: String,
    pub title: String,
    /// What to do, one short sentence each.
    pub steps: Vec<String>,
    /// Text to type exactly, shown large.
    #[serde(default)]
    pub text: Option<String>,
    /// Planned time.
    pub seconds: u32,
    /// Needs beyond the stage's.
    #[serde(default)]
    pub needs: Vec<Need>,
    #[serde(default)]
    pub prepare: Vec<Act>,
    #[serde(default)]
    pub cues: Vec<Cue>,
    pub claims: Vec<Claim>,
    #[serde(default)]
    pub questions: Vec<Question>,
    /// Nothing may arrive for this long before the gesture closes.
    #[serde(default = "quiet")]
    pub quiet_ms: u64,
    /// How long yebisu has for its part once the hand did its own.
    #[serde(default = "settle")]
    pub settle_ms: u64,
    /// The gesture lets the owner type anything, so its input is not stray.
    #[serde(default)]
    pub free_input: bool,
    /// The app does all of it: the gesture ends by itself, also when a check
    /// failed or found nothing to judge. `seconds` is the longest it takes. What
    /// was found is in the results; the owner presses nothing.
    #[serde(default)]
    pub alone: bool,
}

fn quiet() -> u64 {
    QUIET_MS
}

fn settle() -> u64 {
    SETTLE_MS
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub id: String,
    pub stages: Vec<Stage>,
    pub gestures: Vec<Gesture>,
}

impl Catalog {
    pub fn parse(text: &str) -> Result<Self> {
        let catalog: Self = serde_json::from_str(text)?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// Only the gestures `keep` accepts, with the stages they need.
    pub fn select(&self, keep: impl Fn(&Gesture) -> bool) -> Self {
        let gestures: Vec<Gesture> = self.gestures.iter().filter(|g| keep(g)).cloned().collect();
        let used: BTreeSet<&str> = gestures.iter().map(|g| g.stage.as_str()).collect();
        Self {
            id: self.id.clone(),
            stages: self
                .stages
                .iter()
                .filter(|stage| used.contains(stage.id.as_str()))
                .cloned()
                .collect(),
            gestures,
        }
    }

    pub fn seconds(&self) -> u32 {
        self.gestures.iter().map(|gesture| gesture.seconds).sum()
    }

    /// The part of it in which the owner only waits.
    pub fn seconds_alone(&self) -> u32 {
        let alone = self.gestures.iter().filter(|gesture| gesture.alone);
        alone.map(|gesture| gesture.seconds).sum()
    }

    pub fn stage(&self, id: &str) -> Option<&Stage> {
        self.stages.iter().find(|stage| stage.id == id)
    }

    /// The items the catalog settles.
    pub fn items(&self) -> BTreeSet<&str> {
        self.gestures
            .iter()
            .flat_map(|gesture| &gesture.claims)
            .flat_map(|claim| &claim.items)
            .map(String::as_str)
            .collect()
    }
}

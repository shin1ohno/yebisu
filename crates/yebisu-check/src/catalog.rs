//! What the owner is asked to do, in order, and what each gesture settles.
//! `catalog/*.json` holds the text, a file for each stage, and `index.json` the
//! sessions ([`Program`]); the owner reads Japanese, so `title`, `steps`, `say`,
//! `ask` and `label` are Japanese.
use crate::{
    Result,
    checks::{Check, Pattern},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod act;
pub mod cycle;
mod keep;
mod line;
mod program;
mod validate;

pub use act::{Act, Column, FaultKind, Fillable, Row, Where};
pub use cycle::Cycle;
pub use keep::{Keep, Keepable};
pub use line::Line;
pub use program::{Device, Planned, Program};

/// Nothing may come for this long before a gesture closes whose claims say that
/// something does not come.
pub(crate) const QUIET_MS: u64 = 900;
/// The same where the claims are only about what came, or about input: what a host
/// receives later still fails the gesture it came from (`Session::push`).
const SHORT_QUIET_MS: u64 = 500;
/// A hand that presses one key again and again goes on for one or two more.
const OVERSHOOT_MS: u64 = 1000;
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
    /// All that the page asks for, as far as the app can see it, such as a keyboard
    /// that is attached: the stage then begins without a tap, also when it is so
    /// already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_when: Option<Check>,
    /// A text that a button of the page puts on the pasteboard, for another app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
}

/// A picture beside a question that compares with one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drawing {
    /// A bordered box with round corners, an underlined line and an image, as GPUI
    /// draws them on this screen.
    Sample,
    /// These parts as they lay to each other when they were painted last, in this
    /// gesture or an earlier one.
    Parts(Vec<String>),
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
    /// The devices it is about; without any, every iPad. On another one the claim
    /// is no part of the session.
    #[serde(default, rename = "for", skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<Device>,
    /// The gesture that settles these items if it can. This claim counts only where that
    /// one decided nothing, and then in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead_of: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<Drawing>,
}

/// A line of the card that stands there only for a while, or a ring around a part that
/// the hand has to find. It is none of the steps: it says what they leave out because it
/// may not be needed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hint {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub say: String,
    /// The ring lies where this part was painted last, also when it is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// From here on; without it, all the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Pattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Pattern>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gesture {
    pub id: String,
    /// Left out in a stage's own file.
    #[serde(default)]
    pub stage: String,
    pub title: String,
    /// It goes on where the gesture before it ended: nothing is arranged and the
    /// owner goes on without a break. `prepare` is done only when it is repeated
    /// alone, or when the gesture before it did not pass.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub goes_on: bool,
    /// What to do, one short sentence each.
    pub steps: Vec<Line>,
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
    /// A motion that is repeated while the app changes the settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Cycle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<Hint>,
    /// `{word}` anywhere in the gesture stands for the first of these in the first
    /// attempt, for the second in the next: a text that the owner did not see before, or
    /// a simpler case after a failure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// What a later gesture asks about this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keeps: Vec<Keep>,
    /// Nothing may arrive for this long before the gesture closes. Left out, it is
    /// as short as the claims allow ([`Gesture::quiet`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_ms: Option<u64>,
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

fn settle() -> u64 {
    SETTLE_MS
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    /// The session's name in [`Program`].
    pub id: String,
    pub stages: Vec<Stage>,
    pub gestures: Vec<Gesture>,
    /// Items that only another session asks about.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub elsewhere: BTreeSet<String>,
}

/// What `words` replaces.
const WORD: &str = "{word}";

impl Gesture {
    /// The gesture as it is in this attempt, counted from 1; `None` when it is the same
    /// in all of them.
    pub(crate) fn in_attempt(&self, attempt: u32) -> Option<Self> {
        let at = usize::try_from(attempt.saturating_sub(1)).unwrap_or(0);
        let word = self.words.get(at % self.words.len().max(1))?;
        let text = serde_json::to_string(self).ok()?;
        serde_json::from_str(&text.replace(WORD, word)).ok()
    }

    /// Nothing may arrive for this long before the gesture closes.
    pub fn quiet(&self) -> u64 {
        if let Some(ms) = self.quiet_ms {
            return ms;
        }
        let mut checks = self.claims.iter().flat_map(Claim::every_check);
        if self.cycle.is_some() {
            OVERSHOOT_MS
        } else if self.alone && checks.all(|check| matches!(check, Check::Auto { .. })) {
            // Each of them has its answer.
            0
        } else if checks.any(Check::minds_what_comes_later) {
            QUIET_MS
        } else {
            SHORT_QUIET_MS
        }
    }

    /// Everything the app or a host may do for it.
    pub fn acts(&self) -> impl Iterator<Item = &Act> {
        let cued = self.cues.iter().map(|cue| &cue.act);
        let cycle = self.cycle.iter().flat_map(Cycle::acts);
        self.prepare.iter().chain(cued).chain(cycle)
    }
}

impl Claim {
    fn is_for(&self, device: Device) -> bool {
        if self.devices.is_empty() {
            device != Device::Mac
        } else {
            self.devices.contains(&device)
        }
    }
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
            elsewhere: self.elsewhere.clone(),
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

    /// Whether a question has a drawing of this part, or a hint a ring around it.
    pub fn draws(&self, part: &str) -> bool {
        let mut questions = self.gestures.iter().flat_map(|gesture| &gesture.questions);
        let mut hints = self.gestures.iter().flat_map(|gesture| &gesture.hints);
        questions.any(|question| {
            matches!(&question.drawing, Some(Drawing::Parts(parts)) if parts.iter().any(|one| one == part))
        }) || hints.any(|hint| hint.at.as_deref() == Some(part))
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

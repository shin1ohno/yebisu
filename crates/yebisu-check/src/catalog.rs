//! What the owner is asked to do, in order, and what each gesture settles.
//! `catalog/*.json` holds the text; the owner reads Japanese, so `title`,
//! `steps`, `say`, `ask` and `label` are Japanese.
use crate::{
    Error, Result,
    checks::{Check, Pattern},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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

/// Something the app or a practice host does without the owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Shows the terminal of a practice host (`h1`, `h1b`, `h2`, `h2b`) as
    /// every gesture starts: an empty prompt in pane `p1`, which has the
    /// focus, no key reports, no popup and no fault left from before. A
    /// repeated gesture opens it again.
    Open { host: String },
    /// Types a line into the practice shell from the host's side.
    Shell { host: String, line: String },
    /// Prints text on a pane without a shell.
    Print { host: String, text: String },
    /// Moves the prompt right until `left` columns remain before the edge of
    /// the pane, so a short text reaches the edge on every iPad.
    Indent { host: String, left: u16 },
    /// Sets one of yebisu's own options for this gesture.
    Set {
        option: String,
        value: serde_json::Value,
    },
    /// Another controller moves the host's focus to `pane`.
    FocusPane { host: String, pane: String },
    /// Another controller opens or closes a popup.
    Popup { host: String, show: bool },
    /// The host answers commands only after `ms`.
    Delay { host: String, ms: u64 },
    /// The host refuses the next command.
    Refuse { host: String },
    /// The connection breaks.
    Drop { host: String },
    /// New connections succeed again.
    Restore { host: String },
    /// The host's daemon restarts with a new boot id.
    Restart { host: String },
    /// The host speaks an incompatible version from now on.
    Incompatible { host: String, on: bool },
    /// The program asks for key reports with releases (kitty flags).
    ReportKeys { host: String, on: bool },
    /// Puts a text on the pasteboard.
    CopyText { text: String },
    /// Puts a generated image on the pasteboard.
    CopyImage { width: u32, height: u32 },
    /// Runs a named check on the device.
    Auto { name: String },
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
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    pub ask: String,
    pub choices: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gesture {
    pub id: String,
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
    /// The gesture lets the owner type anything, so its input is not stray.
    #[serde(default)]
    pub free_input: bool,
}

fn quiet() -> u64 {
    900
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub id: String,
    pub stages: Vec<Stage>,
    pub gestures: Vec<Gesture>,
}

impl Catalog {
    /// The stages of `catalog/`, in session order.
    pub fn shipped() -> Result<Self> {
        Self::parse(include_str!("../catalog/session.json"))
    }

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

    fn validate(&self) -> Result<()> {
        let refuse = |why: String| Err(Error::Catalog(why));
        let mut stages = BTreeSet::new();
        for stage in &self.stages {
            if !stages.insert(&stage.id) {
                return refuse(format!("stage {} appears twice", stage.id));
            }
        }
        let mut ids = BTreeSet::new();
        let mut last_stage = 0;
        for gesture in &self.gestures {
            let id = &gesture.id;
            if !ids.insert(id) {
                return refuse(format!("gesture {id} appears twice"));
            }
            let Some(stage) = self.stages.iter().position(|s| s.id == gesture.stage) else {
                return refuse(format!("{id}: unknown stage {}", gesture.stage));
            };
            if stage < last_stage {
                return refuse(format!("{id}: stage {} comes back later", gesture.stage));
            }
            last_stage = stage;
            if gesture.claims.is_empty() || gesture.steps.is_empty() || gesture.seconds == 0 {
                return refuse(format!("{id}: needs steps, claims and a planned time"));
            }
            gesture.validate_questions()?;
            for claim in &gesture.claims {
                gesture.validate_claim(claim)?;
            }
        }
        Ok(())
    }
}

impl Gesture {
    fn validate_questions(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        for question in &self.questions {
            let refuse = |why: &str| {
                Err(Error::Catalog(format!(
                    "{}: question {} {why}",
                    self.id, question.id
                )))
            };
            if !ids.insert(&question.id) {
                return refuse("appears twice");
            }
            let choices: BTreeSet<&str> = question.choices.iter().map(|c| c.id.as_str()).collect();
            if choices.len() != question.choices.len() {
                return refuse("offers a choice twice");
            }
            if choices.len() < 2 {
                return refuse("offers no choice");
            }
            let read = self.claims.iter().flat_map(|claim| &claim.checks).any(
                |check| matches!(check, Check::Answer { question: id, .. } if *id == question.id),
            );
            if !read {
                return refuse("is asked for no claim");
            }
        }
        Ok(())
    }

    fn validate_claim(&self, claim: &Claim) -> Result<()> {
        let refuse = |why: &str| {
            Err(Error::Catalog(format!(
                "{}: claim {:?} {why}",
                self.id, claim.say
            )))
        };
        if claim.items.is_empty() {
            return refuse("settles no item");
        }
        if claim.checks.is_empty() {
            return refuse("has no check");
        }
        if claim.checks.iter().any(Check::asks_nothing) {
            return refuse("counts to zero, which nothing can show");
        }
        let answers = claim
            .checks
            .iter()
            .filter(|check| matches!(check, Check::Answer { .. }))
            .count();
        if claim.source == Source::Eye && answers == 0 {
            return refuse("needs the owner's eye but asks nothing");
        }
        if claim.source != Source::Eye && answers > 0 {
            return refuse("reads an answer, so its source is the eye");
        }
        if answers == claim.checks.len() {
            // Rule 2: an answer can be given without having done anything.
            return refuse("reads an answer but not whether the gesture was done");
        }
        if claim.source == Source::Hand
            && claim
                .checks
                .iter()
                .all(|check| matches!(check, Check::Auto { .. }))
        {
            return refuse("needs the hand but only runs by itself");
        }
        for check in &claim.checks {
            let Check::Answer {
                question,
                is,
                unsure,
            } = check
            else {
                continue;
            };
            let Some(question) = self.questions.iter().find(|q| q.id == *question) else {
                return refuse("reads a question the gesture does not ask");
            };
            let offered = |choice: &String| question.choices.iter().any(|c| c.id == *choice);
            if !is.iter().chain(unsure).all(offered) {
                return refuse("accepts a choice the question does not offer");
            }
            if is.is_empty() {
                return refuse("accepts no choice, so it cannot pass");
            }
            let settled: BTreeSet<&String> = is.iter().chain(unsure).collect();
            if settled.len() < is.len() + unsure.len() {
                return refuse("reads one choice in two ways");
            }
            if settled.len() >= question.choices.len() {
                return refuse("accepts every choice, so it cannot fail");
            }
        }
        Ok(())
    }
}

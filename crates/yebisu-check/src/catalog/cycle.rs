//! A cycle: the same motion of the hand again and again, while the app changes what
//! it is done under. The card names the key or the marks, large, with how many are
//! left. What each round has to give is said here, and `key_cycle` and `in_round`
//! judge it (`checks/cycle.rs`).
use super::Act;
use crate::{
    checks::{Lines, Pattern},
    event::Pointer,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, rc::Rc};

/// Options by their names in the settings file, and [`KEY_REPORTS`].
pub type State = BTreeMap<String, Value>;

/// Whether the program of the cycle's host asks for every key with its release: no
/// option of yebisu's, but varied like one.
pub const KEY_REPORTS: &str = "key_reports";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cycle {
    /// The practice host on the screen.
    pub host: String,
    /// The cycle begins here; without it, with the owner's turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Pattern>,
    /// Each key comes under every combination of these. The first of them changes
    /// last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vary: Vec<Vary>,
    /// Instead of `vary`: exactly these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<State>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Key>,
    /// Texts to be selected, in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    /// Anything else that the card names in one word, such as the controls of the
    /// Settings sheet, in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<Ask>,
    /// What the app arranges before a round whose state holds `when`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<Before>,
    /// The app waits this long after a release before it changes anything, for what
    /// comes later than a receipt, such as a copy that must not come.
    #[serde(default)]
    pub rest_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vary {
    pub option: String,
    pub values: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Before {
    #[serde(default, skip_serializing_if = "State::is_empty")]
    pub when: State,
    pub acts: Vec<Act>,
}

/// A key that is pressed once in each state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// Spelled as in [`crate::event::chord`].
    pub press: String,
    /// What the card says instead of its signs (`fn ⌘C`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Only in the states that hold these.
    #[serde(default, rename = "in", skip_serializing_if = "State::is_empty")]
    pub within: State,
    /// It is held until it repeated so often.
    #[serde(default)]
    pub repeats: usize,
    /// The first whose `when` the state holds says what one press gives.
    pub gives: Vec<Gives>,
}

/// What exactly one press gives, and nothing beside it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gives {
    #[serde(default, skip_serializing_if = "State::is_empty")]
    pub when: State,
    /// What the host receives, releases included, in the notation of
    /// [`crate::checks::stream`]; empty for nothing. Of a held key it is the press,
    /// `{repeats}` and what follows the release.
    #[serde(default)]
    pub input: String,
    /// The width and height of the image that `input` names, in pixels. Left out, any
    /// image will do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<(u32, u32)>,
    /// The one text that goes onto the pasteboard; without it none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copies: Option<Copies>,
    /// Whether yebisu reads the pasteboard. Left out, nothing is said about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads: Option<bool>,
    /// The command of yebisu's that the key runs; `none` when it must run none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Copies {
    Text(String),
    /// All of a printed text, as the pane wraps it.
    Block {
        block: String,
        lines: Lines,
    },
}

/// A text to be selected from one cell to another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// `in_round` names it.
    pub name: String,
    pub by: Pointer,
    /// The text that lies on the screen, as `before` or the gesture printed it.
    pub block: String,
    pub from: Place,
    pub to: Place,
    /// The round is over with this, such as Copy in the edit bar.
    pub ends: Pattern,
    /// And this much later, for what comes of it and for what must not.
    #[serde(default = "rest")]
    pub rest_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<Act>,
    /// Done while the range still stands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<Act>,
}

/// One motion that the card names large.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// `in_round` names it.
    pub name: String,
    /// The word on the card: a control (`Compact`), or what to do (`ロック`).
    pub say: String,
    /// What the hand does: a touch on the control. After that the rest is yebisu's.
    pub hand: Pattern,
    /// The same done twice, or something else that brings `done` about too, such as the
    /// Paste of another menu. The round is asked for again then, and says nothing of
    /// yebisu, unless the first time had given nothing before the second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slip: Option<Pattern>,
    /// The round is over with this, such as the control drawn as chosen.
    pub done: Pattern,
    /// As for a text.
    #[serde(default = "rest")]
    pub rest_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<Act>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<Act>,
}

/// A cell of a printed text. A wide character has two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The row of the text on the screen, wrapped ones counted; -1 is the last.
    #[serde(default)]
    pub row: i32,
    /// The column; without it the middle of what the row holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u16>,
    /// So many columns beside it will do.
    #[serde(default)]
    pub near: u16,
}

/// What a tap does is in the record within a few frames.
fn rest() -> u64 {
    300
}

/// One round: a key in a state, a text or a word.
#[derive(Clone, Debug, PartialEq)]
pub enum Round<'a> {
    Press(&'a Key, Rc<State>),
    Select(&'a Target),
    Do(&'a Ask),
}

/// Whether `state` has every value of `part`.
pub(crate) fn holds(state: &State, part: &State) -> bool {
    let mut parts = part.iter();
    parts.all(|(name, value)| state.get(name) == Some(value))
}

impl Cycle {
    /// Every state, in order; one without a setting when nothing is varied.
    pub(crate) fn every_state(&self) -> Vec<State> {
        if !self.states.is_empty() {
            return self.states.clone();
        }
        let mut all = vec![State::new()];
        for vary in &self.vary {
            all = all
                .iter()
                .flat_map(|state| {
                    vary.values.iter().map(|value| {
                        let mut state = state.clone();
                        state.insert(vary.option.clone(), value.clone());
                        state
                    })
                })
                .collect();
        }
        all
    }

    pub fn rounds(&self) -> Vec<Round<'_>> {
        // One for all the keys that come in it: every claim asks for the rounds.
        let states: Vec<Rc<State>> = self.every_state().into_iter().map(Rc::new).collect();
        let presses = self.keys.iter().flat_map(|key| {
            let states = states.iter().filter(|state| holds(state, &key.within));
            states.map(move |state| Round::Press(key, Rc::clone(state)))
        });
        presses
            .chain(self.targets.iter().map(Round::Select))
            .chain(self.asks.iter().map(Round::Do))
            .collect()
    }

    /// Every act that it may do.
    pub fn acts(&self) -> impl Iterator<Item = &Act> {
        let targets = self.targets.iter();
        let asks = self.asks.iter();
        let before = self.before.iter().flat_map(|before| &before.acts);
        before
            .chain(targets.flat_map(|target| target.before.iter().chain(&target.after)))
            .chain(asks.flat_map(|ask| ask.before.iter().chain(&ask.after)))
    }

    /// The options it changes, by name.
    pub fn options(&self) -> impl Iterator<Item = &str> {
        let varied = self.vary.iter().map(|vary| vary.option.as_str());
        let listed = self.states.iter().flat_map(|state| state.keys());
        varied
            .chain(listed.map(String::as_str))
            .filter(|name| *name != KEY_REPORTS)
    }
}

impl Key {
    /// What one press gives in `state`.
    pub(crate) fn in_state(&self, state: &State) -> Option<&Gives> {
        self.gives.iter().find(|gives| holds(state, &gives.when))
    }
}

impl Round<'_> {
    /// How the record names it.
    pub fn name(&self) -> &str {
        match self {
            Self::Press(key, _) => &key.press,
            Self::Select(target) => &target.name,
            Self::Do(ask) => &ask.name,
        }
    }

    /// What the app arranges for this round alone, and what it does behind it.
    pub(crate) fn own_acts(&self) -> (&[Act], &[Act]) {
        match self {
            Self::Press(..) => (&[], &[]),
            Self::Select(target) => (&target.before, &target.after),
            Self::Do(ask) => (&ask.before, &ask.after),
        }
    }
}

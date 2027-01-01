//! What proves a claim. A check reads the events of one gesture and answers
//! `Pending` until it saw the stimulus it is about, so an empty record never
//! passes, and `Fail` as soon as the record contradicts the claim.
//!
//! The catalog names checks with their arguments (`{"check":"receives", ...}`);
//! every check here has a test that passes on a good record and deliberate
//! breaks of that record that fail it (tests/breaks/).
use crate::{
    catalog::cycle::State,
    event::{Field, Origin, Pointer, Shape},
};
use serde::{Deserialize, Deserializer, Serialize};

mod arrivals;
mod composition;
mod course;
pub(crate) mod cycle;
mod during;
mod facts;
mod judge;
mod keys;
mod lack;
mod nature;
mod noted;
mod painted;
mod panes;
pub mod pattern;
mod placed;
mod printed;
mod scrolls;
mod seen;
mod selects;
mod shape;
mod state;
pub mod stream;

pub use arrivals::Arrival;
pub(crate) use facts::before as fact_before;
pub use facts::{Fact, Moment};
pub(crate) use lack::Lack;
pub use noted::{Note, What};
pub use pattern::Pattern;
pub(crate) use pattern::{Need, words};
pub use printed::cells_of;
pub use seen::Seen;
pub use state::OWNER_SAW;
pub(crate) use state::{answered, is_asked, is_over};

/// Input that did not arrive after this long was lost: a practice host is in
/// the same process and has it within a few frames.
const LOST_MS: u64 = 1500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    /// Not enough was seen yet.
    Pending,
    Pass,
    /// The record contradicts the claim; `at` are the events that show it.
    Fail {
        why: String,
        at: Vec<u64>,
    },
    /// The record cannot answer, whatever comes: the condition of the claim was
    /// not given, or what was seen is a question the owner has to decide first.
    Undecided {
        why: String,
        at: Vec<u64>,
    },
}

impl Verdict {
    pub(crate) fn fail(why: impl Into<String>, at: impl IntoIterator<Item = u64>) -> Self {
        Self::Fail {
            why: why.into(),
            at: at.into_iter().collect(),
        }
    }
    pub(crate) fn undecided(why: impl Into<String>, at: impl IntoIterator<Item = u64>) -> Self {
        Self::Undecided {
            why: why.into(),
            at: at.into_iter().collect(),
        }
    }
    /// The first failure wins, then what cannot be decided, then what is still
    /// to come.
    pub fn all(verdicts: impl IntoIterator<Item = Self>) -> Self {
        let mut open = Self::Pass;
        for verdict in verdicts {
            match (&verdict, &open) {
                (Self::Fail { .. }, _) => return verdict,
                (Self::Undecided { .. }, Self::Pass | Self::Pending)
                | (Self::Pending, Self::Pass) => open = verdict,
                _ => {}
            }
        }
        open
    }
}

/// How often something may happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Times {
    Exactly(usize),
    AtLeast(usize),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Check {
    /// The practice hosts received exactly this and nothing else, in this
    /// order. Notation in [`stream`].
    Receives {
        stream: String,
        /// Only this pane (`h1/p2`) got input; without it, any one pane.
        #[serde(default)]
        at: Option<String>,
        /// Compare key releases too.
        #[serde(default)]
        releases: bool,
        /// It came over this connection of the host.
        #[serde(default)]
        over: Option<Connection>,
    },
    /// No practice host received input after `given` happened (until `until`).
    ReceivesNothing {
        given: Pattern,
        #[serde(default)]
        until: Option<Pattern>,
    },
    /// The pattern happened this often.
    Seen { what: Pattern, times: Times },
    /// The pattern did not happen after `given`.
    Never { what: Pattern, given: Pattern },
    /// Every `first` was followed by its own `then`, optionally within `ms`.
    Follows {
        first: Pattern,
        then: Pattern,
        #[serde(default)]
        ms: Option<u64>,
    },
    /// From each `across` to the next (or to `until`) the fact had the value
    /// from before it, every time it was recorded.
    Kept {
        fact: Fact,
        across: Pattern,
        #[serde(default)]
        until: Option<Pattern>,
    },
    /// The fact differs before and after the last `across`.
    Changed { fact: Fact, across: Pattern },
    /// The fact had this value when the gesture ended: `value`, the value of
    /// another fact (`same_as`), or the one it had itself before the first
    /// `as_before`.
    Is {
        fact: Fact,
        #[serde(
            default,
            deserialize_with = "given_value",
            skip_serializing_if = "Option::is_none"
        )]
        value: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        same_as: Option<Fact>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        as_before: Option<Pattern>,
        /// Numbers, such as a place, may differ by this much.
        #[serde(default)]
        slack: f32,
        given: Pattern,
    },
    /// The fact had this value right before the first `moment`: as a condition, under
    /// what the hand did it.
    Was {
        fact: Fact,
        #[serde(deserialize_with = "serde_json::Value::deserialize")]
        value: serde_json::Value,
        moment: Pattern,
    },
    /// From `given` (to `until`) the number never left these bounds.
    Between {
        fact: Fact,
        #[serde(default)]
        at_least: Option<f64>,
        #[serde(default)]
        at_most: Option<f64>,
        given: Pattern,
        #[serde(default)]
        until: Option<Pattern>,
    },
    /// From `given` to `until` the number went on growing, such as
    /// `mode.heard.HOST`, and never stood still for longer than `gap_ms`.
    Grows {
        fact: Fact,
        gap_ms: u64,
        given: Pattern,
        until: Pattern,
    },
    /// `what` came in quicker succession after `across` than before it.
    Faster { what: Pattern, across: Pattern },
    /// After `across` one side of the panes has gained as many cells as the other
    /// gave up, and every other pane is where it was. With `gone`, that pane closed
    /// and its neighbours alone have its room.
    PanesResized {
        across: Pattern,
        #[serde(default)]
        gone: Option<String>,
    },
    /// Every time `part` was painted after `given`, its cells were those of `text` in
    /// what the practice host had printed last: `underline` and an address.
    OnCells {
        part: String,
        text: String,
        given: Pattern,
    },
    /// Every finger that went up on a part like `on` (`row:*`, `tab:*`) was followed by
    /// one request `method` whose target is what the part is named after: the row under
    /// the finger, not its neighbour.
    Aims { on: String, method: String },
    /// Every image that a host received has the shape of the iPad's screen, whole or
    /// scaled down, and there was one.
    ImageOfTheScreen,
    /// The fact is a text of one emoji that is joined out of several.
    JoinedEmoji { fact: Fact, given: Pattern },
    /// What at least `min` hardware presses, and as many of `chord` if it is given,
    /// left at the hosts, in one of the three ways in which it can be wrong.
    Arrives {
        what: Arrival,
        min: usize,
        #[serde(default)]
        chord: Option<String>,
    },
    /// Every round of the gesture's cycle for the key `press` (for every key without
    /// it) whose state holds `in` was pressed exactly once in exactly that state, and
    /// gave exactly what the cycle says.
    KeyCycle {
        #[serde(default)]
        press: Option<String>,
        #[serde(default, rename = "in")]
        within: State,
    },
    /// `checks` hold on the round `round` of the gesture's cycle, where the hand did
    /// it as the marks say.
    InRound { round: String, checks: Vec<Check> },
    /// A numeric fact went down (`fewer`) or up across `across`.
    Moved {
        fact: Fact,
        fewer: bool,
        across: Pattern,
    },
    /// UIKit handed over marked text with a selected clause that is neither all
    /// of it nor its end, whether `field` took it or not.
    MiddleClause { field: Field },
    /// Each time UIKit asked for a place in the marked text, yebisu offered the
    /// place where it had drawn that range, inside the drawing area, and UIKit
    /// asked about every middle clause that stood for a moment. It says where
    /// the candidate window was sent; where it was is the owner's to say.
    CandidateOnClause {
        #[serde(default = "slack")]
        slack: f32,
        /// Only questions about this field; without it, about any.
        #[serde(default)]
        field: Option<Field>,
        /// The option "Candidate" that has to be in force.
        #[serde(default)]
        shape: Option<Shape>,
        /// Which ranges have to be asked about.
        #[serde(default)]
        range: Span,
        /// UIKit asked again after each of these (a rotation).
        #[serde(default)]
        after: Option<Pattern>,
        /// One of the clauses was drawn within this many points of the right
        /// edge.
        #[serde(default)]
        edge: Option<f32>,
    },
    /// The marked text was not dropped or refused from its first character to
    /// its confirmation.
    StaysMarked { field: Field },
    /// `across` happened `times` times over open marked text of `field`, which
    /// kept its text and clause and was confirmed afterwards.
    CompositionSurvives {
        across: Pattern,
        #[serde(default = "once")]
        times: usize,
        #[serde(default = "terminal")]
        field: Field,
    },
    /// yebisu dropped open marked text. Nothing of it reached a host, and no
    /// text at all did until the hand began something new.
    CompositionDiscarded {
        field: Field,
        /// The hand typed the same text again: one copy, received after the new
        /// marks.
        #[serde(default)]
        same_again: bool,
    },
    /// `chord` ended the marked text without a text, and until it was pressed
    /// again no host received anything.
    CancelledBy { field: Field, chord: String },
    /// At least `times` confirmations, and the hosts received exactly their
    /// text, each once, however the wire split it. A text that yebisu had
    /// dropped and then took from a late confirmation is none of them.
    CommitsArriveOnce { times: usize },
    /// Every confirmation was the text that was marked at that moment.
    ConfirmedAsMarked { field: Field },
    /// A selected clause of the marked text was deleted or replaced, and the
    /// rest stayed marked as it was. A replaced one counts only with text behind it.
    #[serde(alias = "clause_deleted")]
    ClauseEdited {
        field: Field,
        #[serde(default)]
        change: Change,
        /// Only an emoji in the middle counts, which UTF-16 splits in two.
        #[serde(default)]
        emoji: bool,
        /// The caret stood where the clause was.
        #[serde(default)]
        caret: bool,
        /// The hand went on editing the rest.
        #[serde(default)]
        then_edited: bool,
    },
    /// At least `min` hardware presses outside a composition, and each gave the
    /// hosts exactly one character or key, in the same order. It compares the
    /// app with the host, so a mistyped letter does not fail it. A press that
    /// UIKit never delivered is not in the record: only the owner knows of it.
    ///
    /// With `composing`, for marked text and yebisu's own fields: each of at
    /// least `min` presses gave a mark, a confirmation, text in a field or a
    /// receipt. Chords with Option or Command are left out.
    EachPressOnce {
        min: usize,
        #[serde(default)]
        composing: bool,
    },
    /// At least `min` keys of the hardware keyboard were let go. While marked
    /// text is open nothing else shows that a hand typed it there.
    HardwareTyping { min: usize },
    /// The hand let go of the modifier of `chord` before its key.
    ModifierFirst { chord: String },
    /// This text reached the hosts once, and nothing but the text the app was
    /// handed did. Without `text` it is the one text that no key types: an
    /// emoji from the picker.
    TextOnce {
        #[serde(default)]
        text: Option<String>,
    },
    /// The hosts got this line once, ended with Return, after Backspace took
    /// back the slips.
    LineOnce { line: String },
    /// Every input went to this pane (`h1/p2`).
    LandsIn { at: String },
    /// The key gave one press and then at least `min` repeats, without a pause,
    /// until it was let go; each reached a host once, and none came later.
    RepeatsUntilRelease {
        chord: String,
        min: usize,
        #[serde(default = "hardware")]
        origin: Origin,
    },
    /// The owner's answer to a question is one of these.
    /// `unsure` lists the choices of somebody who did not look.
    Answer {
        question: String,
        is: Vec<String>,
        #[serde(default)]
        unsure: Vec<String>,
    },
    /// A check the app ran by itself passed.
    Auto { name: String },
    /// No frame took longer than `ms` after `given`.
    NoStall { ms: u64, given: Pattern },
    /// `checks` hold on the part of the gesture from `from` to the next
    /// `until`; what came before is the state the part started from. With
    /// `each`, every `from` opens a part of its own, which ends at the next one
    /// at the latest. What is still missing when a part ends is a failure.
    During {
        from: Pattern,
        #[serde(default)]
        until: Option<Pattern>,
        #[serde(default)]
        each: bool,
        /// How many parts there must be.
        #[serde(default)]
        times: Option<Times>,
        checks: Vec<Check>,
    },
    /// Whatever `what` was once `given` had happened and the quiet time was
    /// over goes into the result. It proves only that somebody looked: without
    /// another check it settles inventory items of the kind `record` alone.
    Noted {
        name: String,
        what: What,
        given: Pattern,
        /// Answers that leave it open.
        #[serde(default)]
        unsure: Vec<String>,
    },
    /// A drag over `block`, a text the practice host had printed, selected the
    /// text from its first to its last cell, wide characters whole: what is
    /// painted, what is selected and, if asked, what was copied.
    Selects {
        pointer: Pointer,
        block: String,
        #[serde(default)]
        clipboard: Option<Lines>,
    },
    /// The history moved as the finger says.
    Scrolls {
        how: Scrolling,
        #[serde(default = "two_rows")]
        slack_rows: f32,
    },
    /// Where `part` was painted after `given`. The other places are `window`,
    /// `keyboard`, `terminal` or a painted part.
    Placed {
        part: String,
        #[serde(default)]
        inside: Option<String>,
        /// Its bottom is not below the top of this.
        #[serde(default)]
        above: Option<String>,
        /// The two do not share a point.
        #[serde(default)]
        clear_of: Option<String>,
        /// Its top is not above the bottom of this.
        #[serde(default)]
        below: Option<String>,
        /// Its right edge is not right of the left edge of this.
        #[serde(default)]
        left_of: Option<String>,
        /// It reaches from the left to the right edge of this.
        #[serde(default)]
        spans: Option<String>,
        /// Its middle is at most `off` points beside the middle of this, across.
        #[serde(default)]
        centred_on: Option<String>,
        #[serde(default)]
        off: f32,
        /// It ends at most this far above `above`.
        #[serde(default)]
        gap: Option<f32>,
        #[serde(default = "one_point")]
        slack: f32,
        given: Pattern,
        /// In every frame after `given`, not only the last.
        #[serde(default)]
        always: bool,
    },
    /// While text is marked in `field`, the painted composition and clause are
    /// the marked ones. Once it is confirmed or dropped, or after `gone_after`,
    /// nothing of it is painted.
    PaintedAsMarked {
        field: Field,
        #[serde(default)]
        gone_after: Option<Pattern>,
    },
}

/// Which connection of the host input has to come over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    /// The one that was there before.
    Same,
    /// A later one.
    New,
}

/// A range of the marked text that the candidate window belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Span {
    /// A clause that touches neither end: at an end a wrong place may be right
    /// by accident.
    #[default]
    Middle,
    /// The one clause that is all of the text.
    Whole,
    /// The caret between two characters, which GPUI asks about.
    Empty,
}

/// What the hand did to a clause.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    #[default]
    Deleted,
    Replaced,
}

/// How a selection of several rows is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lines {
    /// One line a row.
    Lines,
    /// A line that the pane wrapped is one line again.
    OneLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scrolling {
    /// By as many rows as the finger went, the same way.
    Follows,
    /// It goes on after the lift and slows down.
    Coasts,
    /// A touch stops a coast that was seen.
    Caught,
}

fn slack() -> f32 {
    2.0
}

fn once() -> usize {
    1
}

fn hardware() -> Origin {
    Origin::Hardware
}

fn terminal() -> Field {
    Field::Terminal
}

fn two_rows() -> f32 {
    2.0
}

fn one_point() -> f32 {
    1.0
}

/// `"value": null` asks for null; only a missing `value` is none.
fn given_value<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(deserializer).map(Some)
}

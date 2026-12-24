//! What proves a claim. A check reads the events of one gesture and answers
//! `Pending` until it saw the stimulus it is about, so an empty record never
//! passes, and `Fail` as soon as the record contradicts the claim.
//!
//! The catalog names checks with their arguments (`{"check":"receives", ...}`);
//! every check here has a test that passes on a good record and deliberate
//! breaks of that record that fail it (tests/breaks_*.rs).
use crate::event::{self, Event, Field, KeyPhase, Origin, Received, Stamped, base};
use serde::{Deserialize, Serialize};

mod composition;
mod keys;
pub mod pattern;
mod state;
pub mod stream;

pub use pattern::Pattern;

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
}

impl Verdict {
    pub(crate) fn fail(why: impl Into<String>, at: impl IntoIterator<Item = u64>) -> Self {
        Self::Fail {
            why: why.into(),
            at: at.into_iter().collect(),
        }
    }
    /// The first failure wins, then the first pending answer.
    pub fn all(verdicts: impl IntoIterator<Item = Self>) -> Self {
        let mut pending = false;
        for verdict in verdicts {
            match verdict {
                Self::Fail { .. } => return verdict,
                Self::Pending => pending = true,
                Self::Pass => {}
            }
        }
        if pending { Self::Pending } else { Self::Pass }
    }
}

/// How often something may happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Times {
    Exactly(usize),
    AtLeast(usize),
}

/// A part of the state that can be compared before and after something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fact {
    /// Terminal rows.
    Rows,
    /// Terminal columns.
    Columns,
    /// The marked text and its clause.
    Composition,
    /// Who takes text.
    Focus,
    /// The selected text.
    Selection,
    /// The link generation of a practice host.
    Generation(String),
    /// A named fact of the screen.
    Screen(String),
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
    /// The fact had this value when the gesture ended.
    Is {
        fact: Fact,
        value: serde_json::Value,
        given: Pattern,
    },
    /// A numeric fact went down (`fewer`) or up across `across`.
    Moved {
        fact: Fact,
        fewer: bool,
        across: Pattern,
    },
    /// Marked text with a selected clause that is neither all of it nor its
    /// end was open in `field`.
    MiddleClause { field: Field },
    /// Each time UIKit asked for a place in the marked text, yebisu offered the
    /// place where it had drawn that range, inside the drawing area, and UIKit
    /// asked about every middle clause that stood for a moment. It says where
    /// the candidate window was sent; where it was is the owner's to say.
    CandidateOnClause {
        #[serde(default = "slack")]
        slack: f32,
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
    /// `across` happened `times` times over open marked text of the terminal,
    /// which kept its text and clause and was confirmed afterwards.
    CompositionSurvives {
        across: Pattern,
        #[serde(default = "once")]
        times: usize,
    },
    /// yebisu dropped open marked text. Nothing of it reached a host, and no
    /// text at all did until the hand began something new.
    CompositionDiscarded { field: Field },
    /// `chord` ended the marked text without a text, and until it was pressed
    /// again no host received anything.
    CancelledBy { field: Field, chord: String },
    /// At least `times` confirmations, and the hosts received exactly their
    /// text, each once, however the wire split it.
    CommitsArriveOnce { times: usize },
    /// Every confirmation was the text that was marked at that moment.
    ConfirmedAsMarked { field: Field },
    /// A selected emoji clause in the middle of the marked text was deleted
    /// and the rest stayed marked.
    ClauseDeleted {
        field: Field,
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
    EachPressOnce { min: usize },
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

/// The events of one gesture attempt, with what came before it for the state
/// it started from.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    pub before: &'a [Stamped],
    pub events: &'a [Stamped],
    /// The time of the judgement, for what should have come by now.
    pub now: u64,
}

impl<'a> Seen<'a> {
    pub fn new(record: &'a [Stamped], start: usize) -> Self {
        let start = start.min(record.len());
        Self {
            before: &record[..start],
            events: &record[start..],
            now: record.last().map_or(0, |event| event.ms),
        }
    }
    /// The same events judged at `ms`.
    pub fn at(self, ms: u64) -> Self {
        Self {
            now: self.now.max(ms),
            ..self
        }
    }
    /// Positions of the events `pattern` matches.
    pub(crate) fn hits(&self, pattern: &Pattern) -> Vec<usize> {
        pattern::hits(self, pattern)
    }
    pub(crate) fn first(&self, pattern: &Pattern) -> Option<usize> {
        self.hits(pattern).first().copied()
    }
    pub(crate) fn seq(&self, index: usize) -> u64 {
        self.events.get(index).map_or(0, |event| event.seq)
    }
    fn lost(&self) -> bool {
        self.events
            .iter()
            .any(|event| matches!(event.event, Event::Lost { .. }))
    }
}

impl Check {
    /// Whether it asks for no occurrence at all, so nothing could settle it.
    pub(crate) fn asks_nothing(&self) -> bool {
        matches!(
            self,
            Self::Seen {
                times: Times::Exactly(0) | Times::AtLeast(0),
                ..
            } | Self::CommitsArriveOnce { times: 0 }
                | Self::CompositionSurvives { times: 0, .. }
                | Self::EachPressOnce { min: 0 }
                | Self::HardwareTyping { min: 0 }
                | Self::RepeatsUntilRelease { min: 0, .. }
        )
    }

    /// Whether it can pass although nobody did anything: an answer can be given
    /// at once, and the start of the gesture is no stimulus.
    pub(crate) fn needs_no_stimulus(&self) -> bool {
        match self {
            Self::Answer { .. } => true,
            Self::Never { given, .. }
            | Self::ReceivesNothing { given, .. }
            | Self::Is { given, .. }
            | Self::NoStall { given, .. } => given.is_start(),
            Self::Kept { across, .. } | Self::Changed { across, .. } => across.is_start(),
            Self::Moved { across, .. } => across.is_start(),
            Self::Seen { what, .. } => what.is_start(),
            _ => false,
        }
    }

    /// Whether this check compares what the hosts received.
    pub(crate) fn reads_input(&self) -> bool {
        matches!(
            self,
            Self::Receives { .. }
                | Self::ReceivesNothing { .. }
                | Self::CompositionDiscarded { .. }
                | Self::CancelledBy { .. }
                | Self::CommitsArriveOnce { .. }
                | Self::EachPressOnce { .. }
                | Self::TextOnce { .. }
                | Self::LineOnce { .. }
                | Self::LandsIn { .. }
                | Self::RepeatsUntilRelease { .. }
        )
    }

    /// Whether this check would have failed if this input were wrong. What no
    /// check of a gesture covers is stray. A release counts too: a program that
    /// did not ask for releases must not get one.
    pub(crate) fn covers(&self, what: &Received) -> bool {
        let release = matches!(
            what,
            Received::Key {
                phase: KeyPhase::Up,
                ..
            }
        );
        match self {
            Self::Receives { releases, .. } => *releases || !release,
            Self::CommitsArriveOnce { .. } => {
                matches!(what, Received::Text(_)) || stream::types(what)
            }
            Self::EachPressOnce { .. } => match what {
                Received::Text(text) => text.is_ascii(),
                Received::Key { .. } => !release,
                _ => false,
            },
            Self::TextOnce { .. } => matches!(what, Received::Text(_)),
            Self::RepeatsUntilRelease { chord, .. } => {
                let wanted = event::chord(chord);
                matches!(what, Received::Key { chord: got, .. } if {
                    let got = event::chord(got);
                    got == wanted || (release && base(&got) == base(&wanted))
                })
            }
            _ => false,
        }
    }

    pub fn judge(&self, seen: &Seen<'_>) -> Verdict {
        // Rule 2: nothing passes over a hole in the record.
        if seen.lost() {
            return Verdict::Pending;
        }
        match self {
            Self::Receives {
                stream,
                at,
                releases,
            } => stream::receives(seen, stream, at.as_deref(), *releases),
            Self::ReceivesNothing { given, until } => {
                stream::receives_nothing(seen, given, until.as_ref())
            }
            Self::Seen { what, times } => state::seen(seen, what, *times),
            Self::Never { what, given } => state::never(seen, what, given),
            Self::Follows { first, then, ms } => state::follows(seen, first, then, *ms),
            Self::Kept {
                fact,
                across,
                until,
            } => state::kept(seen, fact, across, until.as_ref()),
            Self::Changed { fact, across } => state::changed(seen, fact, across),
            Self::Is { fact, value, given } => state::is(seen, fact, value, given),
            Self::Moved {
                fact,
                fewer,
                across,
            } => state::moved(seen, fact, *fewer, across),
            Self::MiddleClause { field } => composition::middle_clause(seen, *field),
            Self::CandidateOnClause { slack, after, edge } => {
                composition::candidate_on_clause(seen, *slack, after.as_ref(), *edge)
            }
            Self::StaysMarked { field } => composition::stays_marked(seen, *field),
            Self::CompositionSurvives { across, times } => {
                composition::survives(seen, across, *times)
            }
            Self::CompositionDiscarded { field } => composition::discarded(seen, *field),
            Self::CancelledBy { field, chord } => composition::cancelled_by(seen, *field, chord),
            Self::CommitsArriveOnce { times } => composition::commits_once(seen, *times),
            Self::ConfirmedAsMarked { field } => composition::confirmed_as_marked(seen, *field),
            Self::ClauseDeleted {
                field,
                caret,
                then_edited,
            } => composition::clause_deleted(seen, *field, *caret, *then_edited),
            Self::EachPressOnce { min } => keys::each_press_once(seen, *min),
            Self::HardwareTyping { min } => keys::hardware_typing(seen, *min),
            Self::ModifierFirst { chord } => keys::modifier_first(seen, chord),
            Self::TextOnce { text } => stream::text_once(seen, text.as_deref()),
            Self::LineOnce { line } => stream::line_once(seen, line),
            Self::LandsIn { at } => stream::lands_in(seen, at),
            Self::RepeatsUntilRelease { chord, min, origin } => {
                keys::repeats_until_release(seen, chord, *min, *origin)
            }
            Self::Answer {
                question,
                is,
                unsure,
            } => state::answer(seen, question, is, unsure),
            Self::Auto { name } => state::auto(seen, name),
            Self::NoStall { ms, given } => state::no_stall(seen, *ms, given),
        }
    }
}

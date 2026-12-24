//! What proves a claim. A check reads the events of one gesture and answers
//! `Pending` until it saw the stimulus it is about, so an empty record never
//! passes, and `Fail` as soon as the record contradicts the claim.
//!
//! The catalog names checks with their arguments (`{"check":"receives", ...}`);
//! every check here has a test that passes on a good record and a deliberate
//! break of that record that fails it (tests/breaks.rs).
use crate::event::{Event, Field, Stamped};
use serde::{Deserialize, Serialize};

mod composition;
pub mod pattern;
mod state;
pub mod stream;

pub use pattern::Pattern;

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
    /// Every `first` was followed by `then`, optionally within `ms`.
    Follows {
        first: Pattern,
        then: Pattern,
        #[serde(default)]
        ms: Option<u64>,
    },
    /// The fact is the same before and after each `across`.
    Kept { fact: Fact, across: Pattern },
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
    /// Each time UIKit asked for the clause's place, yebisu offered the place
    /// where it had drawn that clause, inside the drawing area.
    CandidateOnClause {
        #[serde(default = "slack")]
        slack: f32,
    },
    /// The marked text stayed open and unchanged across `across`, and was
    /// confirmed afterwards.
    CompositionSurvives { across: Pattern },
    /// Marked text was open, then thrown away without reaching a host.
    CompositionDiscarded { field: Field },
    /// Every accepted confirmation of marked text reached a host once.
    CommitsArriveOnce { times: usize },
    /// The key repeated at least `min` times while held and not after release.
    RepeatsUntilRelease { chord: String, min: usize },
    /// The owner's answer to a question is one of these.
    Answer { question: String, is: Vec<String> },
    /// A check the app ran by itself passed.
    Auto { name: String },
    /// No frame took longer than `ms` after `given`.
    NoStall { ms: u64, given: Pattern },
}

fn slack() -> f32 {
    2.0
}

/// The events of one gesture attempt, with what came before it for the state
/// it started from.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    pub before: &'a [Stamped],
    pub events: &'a [Stamped],
}

impl<'a> Seen<'a> {
    pub fn new(record: &'a [Stamped], start: usize) -> Self {
        let start = start.min(record.len());
        Self {
            before: &record[..start],
            events: &record[start..],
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
            Self::Kept { fact, across } => state::kept(seen, fact, across),
            Self::Changed { fact, across } => state::changed(seen, fact, across),
            Self::Is { fact, value, given } => state::is(seen, fact, value, given),
            Self::Moved {
                fact,
                fewer,
                across,
            } => state::moved(seen, fact, *fewer, across),
            Self::MiddleClause { field } => composition::middle_clause(seen, *field),
            Self::CandidateOnClause { slack } => composition::candidate_on_clause(seen, *slack),
            Self::CompositionSurvives { across } => composition::survives(seen, across),
            Self::CompositionDiscarded { field } => composition::discarded(seen, *field),
            Self::CommitsArriveOnce { times } => composition::commits_once(seen, *times),
            Self::RepeatsUntilRelease { chord, min } => state::repeats(seen, chord, *min),
            Self::Answer { question, is } => state::answer(seen, question, is),
            Self::Auto { name } => state::auto(seen, name),
            Self::NoStall { ms, given } => state::no_stall(seen, *ms, given),
        }
    }
}

//! What a check that is still pending waits for. Once the hand did its part and
//! nothing more comes, a missing effect is a failure of yebisu; a missing
//! stimulus never is.
use super::{
    Change, Check, Fact, Pattern, Scrolling, Seen, Verdict, What, composition, course, cycle,
    during,
    facts::{before, is_withheld, may_be, now},
    painted, panes, placed, scrolls, selects, shape, words,
};
use crate::event::{Event, KeyPhase, Origin, TouchPhase};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Lack {
    /// The hand, iPadOS or a practice host did not do its part yet.
    Hand,
    /// Nobody knows from the record: it holds no value to compare with, or only
    /// the owner or iPadOS can answer.
    Unknown,
    /// This is what yebisu had to do.
    Effect(String),
}

impl Lack {
    /// A condition that has not come.
    pub(super) fn of(condition: &Pattern) -> Self {
        if condition.is_outside() {
            Self::Hand
        } else {
            // Another claim of the gesture notices that it is missing.
            Self::Unknown
        }
    }
    /// An event that has not come. Of a sequence only the next step is missing:
    /// before the hand did its own yebisu owes nothing.
    pub(super) fn wanted(seen: &Seen<'_>, pattern: &Pattern) -> Self {
        match pattern {
            Pattern::After { first, then }
            | Pattern::Lasted {
                from: first,
                to: then,
                ..
            } => match seen.first(first) {
                Some(hit) => Self::wanted(&seen.part(hit + 1, None), then),
                None => Self::wanted(seen, first),
            },
            _ if pattern.is_outside() => Self::Hand,
            // It may have come, and its text was withheld.
            _ if !seen.maybe(pattern).is_empty() => Self::Unknown,
            _ => Self::Effect(format!("wanted {}, nothing came", words(pattern))),
        }
    }
    fn effect(why: impl Into<String>) -> Self {
        Self::Effect(why.into())
    }
}

/// How a fact is called in a message.
fn told(value: Option<Value>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |value| value.to_string())
}

/// A fact that did not change across `across`.
fn unmoved(seen: &Seen<'_>, fact: &Fact, across: Option<usize>, pattern: &Pattern) -> Lack {
    let Some(hit) = across else {
        return Lack::of(pattern);
    };
    match before(seen, fact, hit) {
        Some(old) if !is_withheld(&old) => Lack::effect(format!("{} stayed {old}", words(fact))),
        _ => Lack::Unknown,
    }
}

impl Check {
    /// What is missing, for a check whose answer is pending.
    pub(crate) fn lack(&self, seen: &Seen<'_>) -> Lack {
        match self {
            Self::Receives {
                stream,
                at,
                releases,
                ..
            } => match super::stream::receives(seen, stream, at.as_deref(), *releases) {
                // All of it came; the record does not say over which connection.
                Verdict::Pass => Lack::Unknown,
                _ => Lack::effect(format!(
                    "wanted {stream:?}, received {:?}",
                    super::stream::line(seen.events, true)
                )),
            },
            Self::ReceivesNothing { given, until } => match until {
                Some(until) if seen.first(given).is_some() => Lack::wanted(seen, until),
                _ => Lack::of(given),
            },
            Self::Seen { what, .. } => Lack::wanted(seen, what),
            Self::Never { given, .. } | Self::NoStall { given, .. } => Lack::of(given),
            Self::Follows { first, then, .. } => match seen.first(first) {
                Some(_) => Lack::wanted(seen, then),
                None => Lack::of(first),
            },
            Self::Kept {
                fact,
                across,
                until,
            } => match (seen.first(across), until) {
                (None, _) => Lack::of(across),
                (Some(hit), _) if before(seen, fact, hit).is_none() => Lack::Unknown,
                (Some(_), Some(until)) => Lack::wanted(seen, until),
                (Some(_), None) => Lack::Unknown,
            },
            Self::Changed { fact, across } => {
                unmoved(seen, fact, seen.hits(across).last().copied(), across)
            }
            Self::Was { moment, .. } => Lack::of(moment),
            Self::Between { given, until, .. } => course::lack(seen, given, until.as_ref()),
            Self::Grows { given, until, .. } => course::lack(seen, given, Some(until)),
            Self::Faster { across, .. } => Lack::of(across),
            Self::PanesResized { across, gone } => panes::lack(seen, across, gone.as_deref()),
            Self::OnCells { part, given, .. } => match seen.first(given) {
                None => Lack::of(given),
                Some(_) => Lack::effect(format!("{part} was not painted")),
            },
            Self::ImageOfTheScreen => Lack::effect("no image arrived"),
            Self::Aims { on, method } => {
                let lifted = Pattern::Touched {
                    pointer: None,
                    phase: Some(TouchPhase::Ended),
                    on: Some(on.clone()),
                    ended_on: None,
                    ended_off: None,
                    within: None,
                    button: None,
                };
                match seen.first(&lifted) {
                    Some(_) => Lack::effect(format!("{method} was not asked for")),
                    None => Lack::Hand,
                }
            }
            Self::JoinedEmoji { fact, given } => shape::lack(seen, fact, given),
            Self::InRound { round, checks } => cycle::lack(seen, round, checks),
            Self::Moved { fact, across, .. } => unmoved(seen, fact, seen.first(across), across),
            Self::Is { fact, given, .. } => {
                if seen.first(given).is_none() {
                    return Lack::of(given);
                }
                let found = now(seen, fact);
                let asked = self.wanted();
                match asked.of(seen, fact) {
                    Some(wanted)
                        if found.as_ref().is_some_and(|found| {
                            may_be(&wanted, found, f64::from(asked.slack))
                        }) =>
                    {
                        Lack::Unknown
                    }
                    Some(wanted) => Lack::effect(format!(
                        "{} is {}, wanted {wanted}",
                        words(fact),
                        told(found)
                    )),
                    // Of two facts that have to agree one was never told.
                    None => match (asked.same_as, found) {
                        (Some(other), Some(found)) => Lack::effect(format!(
                            "{} is unknown, {} is {found}",
                            words(other),
                            words(fact)
                        )),
                        _ => Lack::Unknown,
                    },
                }
            }
            Self::MiddleClause { .. }
            | Self::HardwareTyping { .. }
            | Self::ModifierFirst { .. }
            // A line with a slip that the hand may still repair.
            | Self::LineOnce { .. } => Lack::Hand,
            // Whether UIKit asks is iPadOS's own doing; the others are the
            // owner's to answer, or the app's to report.
            Self::CandidateOnClause { .. } | Self::Answer { .. } | Self::Auto { .. } => {
                Lack::Unknown
            }
            Self::StaysMarked { .. } | Self::ConfirmedAsMarked { .. } => {
                Lack::effect("no marked text was confirmed")
            }
            Self::CompositionSurvives {
                across,
                times,
                field,
            } => match composition::crossings(seen, *field, across) {
                crossed if crossed >= *times => Lack::effect("the marked text was never confirmed"),
                _ if seen.hits(across).len() < *times => Lack::of(across),
                _ => Lack::Hand,
            },
            Self::CompositionDiscarded { field, .. } => composition::dropped::lack(seen, *field),
            Self::CancelledBy { chord, .. } => {
                let released = Pattern::Key {
                    chord: chord.clone(),
                    phase: Some(KeyPhase::Up),
                    origin: None,
                    command: None,
                    usage: None,
                    characters: None,
                };
                match seen.first(&released) {
                    Some(_) => Lack::effect(format!("{chord} did not end the marked text")),
                    None => Lack::Hand,
                }
            }
            Self::CommitsArriveOnce { times } => {
                Lack::effect(format!("wanted {times} confirmations and their text"))
            }
            Self::ClauseEdited {
                field,
                change,
                emoji,
                then_edited,
                ..
            } => match composition::clause::progress(seen, *field, *change, *emoji) {
                composition::clause::Progress::Nothing => Lack::Hand,
                composition::clause::Progress::Selected => Lack::effect(match change {
                    Change::Deleted => "the selected clause was not deleted",
                    Change::Replaced => "the selected clause was not replaced",
                }),
                composition::clause::Progress::Done if *then_edited => Lack::Hand,
                // How the input method edits a clause is its own doing.
                composition::clause::Progress::Changed | composition::clause::Progress::Done => {
                    Lack::Unknown
                }
            },
            // They count their own presses and notice by themselves what one of
            // them did not give.
            Self::EachPressOnce { .. }
            | Self::RepeatsUntilRelease { .. }
            | Self::Arrives { .. }
            | Self::KeyCycle { .. } => Lack::Hand,
            Self::TextOnce { .. } => Lack::effect("the text did not arrive"),
            Self::LandsIn { at } => Lack::effect(format!("{at} received nothing")),
            Self::During {
                from,
                until,
                each,
                times,
                checks,
            } => {
                let until = until.as_ref();
                let parts = during::parts(seen, from, until, *each);
                during::lack(seen, &parts, from, until, *times, checks)
            }
            Self::Noted { what, given, .. } => match what {
                What::Question(_) => Lack::Unknown,
                _ if seen.first(given).is_none() => Lack::of(given),
                _ => Lack::Unknown,
            },
            Self::Selects {
                pointer,
                block,
                clipboard,
            } => selects::lack(seen, *pointer, block, *clipboard),
            Self::Scrolls { how, slack_rows } => match how {
                Scrolling::Follows if scrolls::panned(seen, *slack_rows) => Lack::Unknown,
                _ => Lack::Hand,
            },
            Self::Placed { given, .. } => match seen.first(given) {
                None => Lack::of(given),
                Some(_) => match placed::now(seen, &self.place()) {
                    placed::Standing::Wrong(why) => Lack::Effect(why),
                    placed::Standing::Right | placed::Standing::Unknown => Lack::Unknown,
                },
            },
            Self::PaintedAsMarked { field, gone_after } => {
                painted::lack(seen, *field, gone_after.as_ref())
            }
        }
    }

    /// The event after which this check waits for yebisu, if it names one.
    pub(crate) fn stimulus(&self) -> Option<&Pattern> {
        let named = match self {
            Self::ReceivesNothing { given, .. }
            | Self::Never { given, .. }
            | Self::Is { given, .. }
            | Self::NoStall { given, .. }
            | Self::Noted { given, .. }
            | Self::Between { given, .. }
            | Self::Grows { given, .. }
            | Self::OnCells { given, .. }
            | Self::JoinedEmoji { given, .. }
            | Self::Placed { given, .. } => given,
            Self::Was { moment, .. } => moment,
            Self::Follows { first, .. } => first,
            Self::Kept { across, .. }
            | Self::Faster { across, .. }
            | Self::PanesResized { across, .. }
            | Self::Changed { across, .. }
            | Self::Moved { across, .. } => across,
            Self::During { from, .. } => from,
            _ => return None,
        };
        (!named.is_start()).then_some(named)
    }

    /// Whether it is something the hand does, and so can name the moment after
    /// which silence is yebisu's. A state that was there before is none.
    pub(crate) fn is_act(&self) -> bool {
        match self {
            Self::Seen { what, .. } => !what.is_start() && what.is_outside(),
            Self::Follows { then, .. } => then.is_outside(),
            Self::HardwareTyping { .. }
            | Self::ModifierFirst { .. }
            | Self::MiddleClause { .. } => true,
            _ => self.stimulus().is_some_and(Pattern::is_outside),
        }
    }

    /// Whether it waits by itself for a motion of the hand, such as a round of the
    /// cycle: silence after that is yebisu's.
    pub(crate) fn is_a_round(&self) -> bool {
        matches!(self, Self::InRound { .. } | Self::Aims { .. })
    }

    /// Whether it fails by itself when what the hand did gave nothing, also when
    /// yebisu refused it.
    pub(crate) fn notices_a_loss(&self) -> bool {
        matches!(
            self,
            Self::EachPressOnce { .. }
                | Self::RepeatsUntilRelease { .. }
                | Self::Arrives { .. }
                | Self::KeyCycle { .. }
                | Self::InRound { .. }
                | Self::TextOnce { .. }
                | Self::Follows { ms: Some(_), .. }
                | Self::Scrolls {
                    how: Scrolling::Follows | Scrolling::Coasts,
                    ..
                }
                | Self::Auto { .. }
        )
    }
}

/// Whether the event is a hardware key going up.
pub(super) fn is_release(event: &Event) -> bool {
    matches!(
        event,
        Event::Key {
            phase: KeyPhase::Up,
            origin: Origin::Hardware,
            ..
        }
    )
}

//! What kind of check one is, for the catalog's validator and for input that no
//! check judges.
use super::{Check, Lines, Seen, Times, What, during, pattern::Need, stream};
use crate::event::{self, Event, KeyPhase, Received, base};

impl Check {
    /// The checks inside it.
    pub(crate) fn inner(&self) -> &[Self] {
        match self {
            Self::During { checks, .. } => checks,
            _ => &[],
        }
    }

    /// It and every check inside it.
    pub(crate) fn all(&self) -> Vec<&Self> {
        let inside = self.inner().iter().flat_map(Self::all);
        std::iter::once(self).chain(inside).collect()
    }

    /// Whether it asks for no occurrence at all, so nothing could settle it.
    pub(crate) fn asks_nothing(&self) -> bool {
        match self {
            Self::Seen { times, .. } => times.is_none(),
            Self::CommitsArriveOnce { times } | Self::CompositionSurvives { times, .. } => {
                *times == 0
            }
            Self::EachPressOnce { min, .. }
            | Self::HardwareTyping { min }
            | Self::RepeatsUntilRelease { min, .. } => *min == 0,
            Self::During { times, checks, .. } => {
                checks.is_empty()
                    || times.is_some_and(Times::is_none)
                    || checks.iter().any(Self::asks_nothing)
            }
            Self::Placed {
                inside,
                above,
                clear_of,
                ..
            } => inside.is_none() && above.is_none() && clear_of.is_none(),
            _ => false,
        }
    }

    /// Whether its arguments contradict each other.
    pub(crate) fn mistake(&self) -> Option<&'static str> {
        match self {
            Self::Is {
                value,
                same_as,
                as_before,
                ..
            } => {
                let named = [value.is_some(), same_as.is_some(), as_before.is_some()];
                let named = named.iter().filter(|named| **named).count();
                (named != 1).then_some("compares a fact with none or several of the three")
            }
            Self::During {
                each: true,
                times: None,
                ..
            } => Some("does not say how many parts there must be"),
            Self::During {
                each: false,
                times: Some(Times::Exactly(2..) | Times::AtLeast(2..)),
                ..
            } => Some("wants several parts and looks at the first one only"),
            Self::Placed {
                gap: Some(_),
                above: None,
                ..
            } => Some("has a gap to nothing"),
            _ => None,
        }
    }

    /// The question it reads, and whether any answer settles it.
    pub fn question(&self) -> Option<(&str, bool)> {
        match self {
            Self::Answer { question, .. } => Some((question, false)),
            Self::Noted {
                what: What::Question(question),
                ..
            } => Some((question, true)),
            _ => None,
        }
    }

    /// Whether it can pass although nobody did anything: an answer can be given
    /// at once, and the start of the gesture is no stimulus.
    pub(crate) fn needs_no_stimulus(&self) -> bool {
        match self {
            Self::Answer { .. } => true,
            Self::Never { given, .. }
            | Self::ReceivesNothing { given, .. }
            | Self::Is { given, .. }
            | Self::NoStall { given, .. }
            | Self::Noted { given, .. }
            | Self::Placed { given, .. } => given.is_start(),
            Self::Kept { across, .. } | Self::Changed { across, .. } => across.is_start(),
            Self::Moved { across, .. } => across.is_start(),
            Self::Seen { what, .. } => what.is_start(),
            Self::During { from, checks, .. } => {
                from.is_start() && checks.iter().all(Self::needs_no_stimulus)
            }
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
        ) || self.inner().iter().any(Self::reads_input)
    }

    /// Whether this check would have failed if the input at `index` of `seen`
    /// were wrong. What no check of a gesture covers is stray, and so is what
    /// lies outside every part that a `during` judges. A release counts too: a
    /// program that did not ask for releases must not get one.
    pub(crate) fn covers(&self, seen: &Seen<'_>, index: usize) -> bool {
        let Some(Event::Received { what, .. }) = seen.events.get(index).map(|e| &e.event) else {
            return false;
        };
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
            Self::EachPressOnce {
                composing: false, ..
            } => match what {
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
            Self::During {
                from,
                until,
                each,
                checks,
                ..
            } => during::parts(seen, from, until.as_ref(), *each)
                .iter()
                .filter(|part| part.holds(index))
                .any(|part| {
                    let (view, index) = part.inside(seen, index);
                    checks.iter().any(|check| check.covers(&view, index))
                }),
            // It is written down as it is, so the gesture asked for it.
            Self::Noted {
                what: What::Received,
                given,
                ..
            } => seen.first(given).is_some_and(|given| given < index),
            _ => false,
        }
    }

    /// What a condition made of this check rests on yebisu for; `None` when it
    /// is no condition at all.
    pub(crate) fn needs(&self) -> Option<Vec<Need>> {
        let of = |patterns: &[&super::Pattern]| {
            Some(
                patterns
                    .iter()
                    .flat_map(|pattern| pattern.needs())
                    .collect(),
            )
        };
        let about = |fact: &super::Fact, value: Option<&serde_json::Value>| {
            if fact.is_outside() {
                Vec::new()
            } else {
                vec![Need::Holds(fact.clone(), value.cloned())]
            }
        };
        match self {
            Self::HardwareTyping { .. }
            | Self::ModifierFirst { .. }
            | Self::MiddleClause { .. }
            | Self::Answer { .. } => Some(Vec::new()),
            Self::Auto { name } if name.starts_with("option:") => Some(Vec::new()),
            Self::Seen { what, .. } => of(&[what]),
            Self::Never { what, given } => of(&[what, given]),
            Self::Follows { first, then, .. } => of(&[first, then]),
            Self::Is {
                fact,
                value,
                same_as,
                as_before,
                given,
                ..
            } => {
                let mut all = about(fact, value.as_ref());
                all.extend(same_as.iter().flat_map(|other| about(other, None)));
                all.extend(as_before.iter().flat_map(super::Pattern::needs));
                all.extend(given.needs());
                Some(all)
            }
            Self::Kept {
                fact,
                across,
                until,
            } => {
                let until = until.iter().flat_map(super::Pattern::needs);
                Some(
                    about(fact, None)
                        .into_iter()
                        .chain(across.needs())
                        .chain(until)
                        .collect(),
                )
            }
            Self::Changed { fact, across } => Some([about(fact, None), across.needs()].concat()),
            Self::During {
                from,
                until,
                checks,
                ..
            } => {
                let mut all = from.needs();
                all.extend(until.iter().flat_map(super::Pattern::needs));
                for check in checks {
                    all.extend(check.needs()?);
                }
                Some(all)
            }
            _ => None,
        }
    }

    /// Whether this check fails when yebisu does not bring `need`.
    pub(crate) fn notices(&self, need: &Need) -> bool {
        let here = match (self, need) {
            (Self::Seen { what, .. } | Self::Follows { then: what, .. }, Need::Happens(wanted)) => {
                what == wanted
            }
            (Self::Seen { what, .. } | Self::Follows { then: what, .. }, Need::Painted(part)) => {
                matches!(what, super::Pattern::Drawn { part: drawn, gone: false, .. } if drawn == part)
            }
            (Self::Placed { part: drawn, .. }, Need::Painted(part)) => drawn == part,
            (Self::Is { fact, value, .. }, Need::Holds(wanted, needed)) => {
                fact == wanted && (needed.is_none() || value == needed)
            }
            (
                Self::Changed { fact, .. } | Self::Moved { fact, .. } | Self::Kept { fact, .. },
                Need::Holds(wanted, None),
            ) => fact == wanted,
            _ => false,
        };
        here || self.inner().iter().any(|check| check.notices(need))
    }

    /// What it waits for before it says anything. Each is a condition like those
    /// of the claim: yebisu must not be able to keep it from coming unnoticed.
    pub(crate) fn waits_for(&self) -> Vec<&super::Pattern> {
        let more = match self {
            Self::CompositionSurvives { across, .. } => Some(across),
            Self::CandidateOnClause { after, .. } => after.as_ref(),
            Self::PaintedAsMarked { gone_after, .. } => gone_after.as_ref(),
            Self::Is { as_before, .. } => as_before.as_ref(),
            _ => None,
        };
        self.stimulus().into_iter().chain(more).collect()
    }
}

impl Times {
    fn is_none(self) -> bool {
        matches!(self, Self::Exactly(0) | Self::AtLeast(0))
    }
}

impl Lines {
    /// Between two rows of a copied selection; `wrapped` when the pane broke
    /// the line there.
    pub(super) fn between(self, wrapped: bool) -> &'static str {
        match self {
            Self::OneLine if wrapped => "",
            _ => "\n",
        }
    }
}

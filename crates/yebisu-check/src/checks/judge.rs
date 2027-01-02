//! Which function answers which check.
use super::{
    Check, Seen, Verdict, arrivals, composition, course, cycle, during, keys, noted, painted,
    panes, placed, scrolls, selects, shape, state, stream,
};

impl Check {
    pub fn judge(&self, seen: &Seen<'_>) -> Verdict {
        // Rule 2: nothing passes over a hole in the record.
        if seen.has_hole() {
            return Verdict::Pending;
        }
        match self {
            Self::Receives {
                stream,
                at,
                releases,
                over,
            } => Verdict::all([
                stream::receives(seen, stream, at.as_deref(), *releases),
                over.map_or(Verdict::Pass, |over| stream::came_over(seen, over)),
            ]),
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
            Self::Is { fact, given, .. } => state::is(seen, fact, self.wanted(), given),
            Self::Was {
                fact,
                value,
                moment,
            } => course::was(seen, fact, value, moment),
            Self::Between {
                fact,
                at_least,
                at_most,
                given,
                until,
            } => {
                let bounds = course::Bounds {
                    at_least: *at_least,
                    at_most: *at_most,
                    given,
                    until: until.as_ref(),
                };
                course::between(seen, fact, bounds)
            }
            Self::Grows {
                fact,
                gap_ms,
                given,
                until,
            } => course::grows(seen, fact, *gap_ms, given, until),
            Self::Faster { what, across } => course::faster(seen, what, across),
            Self::PanesResized { across, gone } => panes::resized(seen, across, gone.as_deref()),
            Self::OnCells { part, text, given } => panes::on_cells(seen, part, text, given),
            Self::Aims { on, method } => state::aims(seen, on, method),
            Self::ImageOfTheScreen => shape::image_of_the_screen(seen),
            Self::JoinedEmoji { fact, given } => shape::joined_emoji(seen, fact, given),
            Self::Arrives { what, min, chord } => {
                arrivals::judge(seen, *what, *min, chord.as_deref())
            }
            Self::KeyCycle { press, within } => cycle::keys(seen, press.as_deref(), within),
            Self::InRound { round, checks } => cycle::in_round(seen, round, checks),
            Self::Moved {
                fact,
                fewer,
                across,
            } => state::moved(seen, fact, *fewer, across),
            Self::MiddleClause { field } => composition::middle_clause(seen, *field),
            Self::CandidateOnClause {
                slack,
                field,
                shape,
                range,
                after,
                edge,
            } => composition::candidate::on_clause(
                seen,
                &composition::candidate::Wanted {
                    slack: *slack,
                    field: *field,
                    shape: *shape,
                    range: *range,
                    after: after.as_ref(),
                    edge: *edge,
                },
            ),
            Self::StaysMarked { field } => composition::stays_marked(seen, *field),
            Self::CompositionSurvives {
                across,
                times,
                field,
            } => composition::survives(seen, *field, across, *times),
            Self::CompositionDiscarded { field, same_again } => {
                composition::dropped::discarded(seen, *field, *same_again)
            }
            Self::CancelledBy { field, chord } => composition::cancelled_by(seen, *field, chord),
            Self::CommitsArriveOnce { times } => composition::dropped::commits_once(seen, *times),
            Self::ConfirmedAsMarked { field } => composition::confirmed_as_marked(seen, *field),
            Self::ClauseEdited {
                field,
                change,
                emoji,
                caret,
                then_edited,
            } => composition::clause::edited(
                seen,
                *field,
                &composition::clause::Wanted {
                    change: *change,
                    emoji: *emoji,
                    caret: *caret,
                    then_edited: *then_edited,
                },
            ),
            Self::EachPressOnce { min, composing } => {
                if *composing {
                    keys::composing::each_press(seen, *min)
                } else {
                    keys::each_press_once(seen, *min)
                }
            }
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
            Self::During {
                from,
                until,
                each,
                times,
                checks,
            } => during::judge(
                seen,
                &during::parts(seen, from, until.as_ref(), *each),
                until.as_ref(),
                *times,
                checks,
            ),
            Self::Noted {
                what,
                given,
                unsure,
                ..
            } => noted::judge(seen, what, given, unsure),
            Self::Selects {
                pointer,
                block,
                clipboard,
            } => selects::judge(seen, *pointer, block, *clipboard),
            Self::Scrolls { how, slack_rows } => scrolls::judge(seen, *how, *slack_rows),
            Self::Placed { given, always, .. } => {
                placed::judge(seen, &self.place(), given, *always)
            }
            Self::PaintedAsMarked { field, gone_after } => {
                painted::as_marked(seen, *field, gone_after.as_ref())
            }
        }
    }

    /// What an `is` compares with; nothing for any other check.
    pub(super) fn wanted(&self) -> state::Wanted<'_> {
        match self {
            Self::Is {
                value,
                same_as,
                as_before,
                slack,
                ..
            } => state::Wanted {
                value: value.as_ref(),
                same_as: same_as.as_ref(),
                as_before: as_before.as_ref(),
                slack: *slack,
            },
            _ => state::Wanted {
                value: None,
                same_as: None,
                as_before: None,
                slack: 0.0,
            },
        }
    }

    /// What a `placed` asks for; nothing for any other check.
    pub(super) fn place(&self) -> placed::Wanted<'_> {
        match self {
            Self::Placed {
                part,
                inside,
                above,
                clear_of,
                below,
                left_of,
                spans,
                centred_on,
                off,
                gap,
                slack,
                ..
            } => placed::Wanted {
                part,
                others: [
                    (inside, placed::Side::Inside),
                    (above, placed::Side::Above),
                    (clear_of, placed::Side::ClearOf),
                    (below, placed::Side::Below),
                    (left_of, placed::Side::LeftOf),
                    (spans, placed::Side::Spans),
                    (centred_on, placed::Side::CentredOn),
                ]
                .map(|(name, side)| (name.as_deref(), side)),
                off: *off,
                gap: *gap,
                slack: *slack,
            },
            _ => placed::Wanted {
                part: "",
                others: [(None, placed::Side::Inside); placed::SIDES],
                off: 0.0,
                gap: None,
                slack: 0.0,
            },
        }
    }
}

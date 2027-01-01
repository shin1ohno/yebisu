//! Where the candidate window was told to go.
use super::{Clause, is_middle, utf16};
use crate::{
    checks::{Fact, Pattern, Seen, Span, Verdict, facts::before},
    event::{Asker, Event, Field, Rect, Shape},
};

/// A clause that stood this long was looked at, so UIKit had to be told where
/// it is; the hand may pass over others faster than UIKit asks.
const STOOD_MS: u64 = 500;
/// A candidate window that jumps back within this time was not seen elsewhere.
const CORRECTED_MS: u64 = 400;

/// What the check asks for.
pub(in crate::checks) struct Wanted<'a> {
    pub(in crate::checks) slack: f32,
    pub(in crate::checks) field: Option<Field>,
    pub(in crate::checks) shape: Option<Shape>,
    pub(in crate::checks) range: Span,
    pub(in crate::checks) after: Option<&'a Pattern>,
    pub(in crate::checks) edge: Option<f32>,
}

impl Wanted<'_> {
    /// Whether this range of the text has to be asked about.
    fn asks(&self, text: &str, clause: Clause) -> bool {
        let length = utf16(text);
        match self.range {
            Span::Middle => is_middle(text, clause),
            Span::Whole => length > 0 && clause == Some((0, length)),
            Span::Empty => {
                clause.is_some_and(|(start, end)| start == end && start > 0 && end < length)
            }
        }
    }

    /// Whether the event is about the field. One that does not say which field
    /// it is about proves nothing about a field that is asked for.
    fn is_about(&self, event: &Event) -> bool {
        let Some(wanted) = self.field else {
            return true;
        };
        match event {
            Event::Mark { field, .. }
            | Event::Commit { field, .. }
            | Event::Discard { field, .. } => *field == wanted,
            Event::Candidate { field, .. } => *field == Some(wanted),
            _ => true,
        }
    }
}

/// A range on the screen that has to be asked about, while nothing about it
/// changed.
struct Stood {
    range: (usize, usize),
    since: u64,
    until: Option<u64>,
    proved: bool,
    /// Its drawn place was near the right edge.
    near: bool,
}

impl Stood {
    fn new(range: (usize, usize), since: u64) -> Self {
        Self {
            range,
            since,
            until: None,
            proved: false,
            near: false,
        }
    }
}

/// The offered place must be the drawn place of the same range, every time. A
/// place that is right only because the clause is at the end of the text, or
/// because UIKit asked about something else, proves nothing: each middle
/// clause that stood for a moment must have been asked for, and after each
/// `after` again, because the grid is another one.
pub(in crate::checks) fn on_clause(seen: &Seen<'_>, wanted: &Wanted<'_>) -> Verdict {
    let Wanted { after, edge, .. } = *wanted;
    let asks = |text: &str, clause: Clause| wanted.asks(text, clause);
    let afters = after.map(|after| seen.hits(after)).unwrap_or_default();
    // Each of these begins another grid, which has to be asked about again.
    let mut turns = seen.hits(&Pattern::Rotated);
    turns.extend(&afters);
    turns.sort_unstable();
    turns.dedup();
    let mut stood: Vec<Stood> = Vec::new();
    for (index, event) in seen.events.iter().enumerate() {
        let close = |stood: &mut Vec<Stood>| {
            if let Some(last) = stood.last_mut() {
                last.until.get_or_insert(event.ms);
            }
        };
        if turns.contains(&index)
            && let Some(range) = stood
                .last()
                .filter(|last| last.until.is_none())
                .map(|last| last.range)
        {
            close(&mut stood);
            stood.push(Stood::new(range, event.ms));
        }
        if !wanted.is_about(&event.event) {
            continue;
        }
        match &event.event {
            Event::Mark {
                accepted: false, ..
            } => close(&mut stood),
            Event::Mark { text, selected, .. } => {
                let same = stood
                    .last()
                    .is_some_and(|last| last.until.is_none() && Some(last.range) == *selected);
                if same && asks(text, *selected) {
                    continue;
                }
                close(&mut stood);
                if let Some(range) = selected.filter(|_| asks(text, *selected)) {
                    stood.push(Stood::new(range, event.ms));
                }
            }
            Event::Commit { .. } | Event::Discard { .. } => close(&mut stood),
            Event::Candidate { .. } => {
                let Some(question) = Question::of(seen, index) else {
                    continue;
                };
                if let Some(wrong) = question.misplaced(wanted) {
                    if corrected(seen, index, question.range, wanted) {
                        continue;
                    }
                    if seen.now < event.ms + CORRECTED_MS {
                        return Verdict::Pending;
                    }
                    return Verdict::fail(wrong, [event.seq]);
                }
                let Some(painted) = question.painted.filter(|_| question.proves(wanted)) else {
                    continue;
                };
                let near = edge.is_none_or(|edge| question.area.right() - painted.right() <= edge);
                if let Some(last) = stood.last_mut()
                    && last.until.is_none()
                    && last.range.0 == question.range.0
                    && painted.h > 0.0
                {
                    last.proved = true;
                    last.near |= near;
                }
            }
            _ => {}
        }
    }
    let shown = |stood: &Stood| stood.until.unwrap_or(seen.now).saturating_sub(stood.since);
    let passed_over = stood
        .iter()
        .any(|stood| !stood.proved && shown(stood) >= STOOD_MS);
    let asked_again = afters.iter().all(|after| {
        let from = seen.events[*after].ms;
        let next = turns.iter().find(|turn| *turn > after);
        let to = next.map(|next| seen.events[*next].ms);
        stood.iter().any(|stood| {
            stood.proved && stood.since >= from && to.is_none_or(|to| stood.since < to)
        })
    });
    if passed_over
        || !asked_again
        || (after.is_some() && afters.is_empty())
        || !stood.iter().any(|stood| stood.proved && stood.near)
    {
        Verdict::Pending
    } else {
        Verdict::Pass
    }
}

/// Whether UIKit soon asked for the same range again and got the right place,
/// as it does when the window turns between two drawings.
fn corrected(seen: &Seen<'_>, at: usize, range: (usize, usize), wanted: &Wanted<'_>) -> bool {
    let since = seen.events[at].ms;
    (at + 1..seen.events.len())
        .take_while(|later| seen.events[*later].ms <= since + CORRECTED_MS)
        .filter_map(|later| Question::of(seen, later))
        .any(|later| {
            later.range == range && later.painted.is_some() && later.misplaced(wanted).is_none()
        })
}

/// One question about a place, and the answer.
struct Question {
    range: (usize, usize),
    offered: Rect,
    painted: Option<Rect>,
    area: Rect,
    shape: Option<Shape>,
    asked_by: Asker,
    /// The width of a cell at that moment.
    cell: Option<f32>,
}

impl Question {
    fn of(seen: &Seen<'_>, index: usize) -> Option<Self> {
        let Event::Candidate {
            range,
            offered,
            painted,
            area,
            shape,
            asked_by,
            ..
        } = &seen.events.get(index)?.event
        else {
            return None;
        };
        let cell = before(seen, &Fact::Cell, index).and_then(|cell| cell[0].as_f64());
        Some(Self {
            range: *range,
            offered: *offered,
            painted: *painted,
            area: *area,
            shape: *shape,
            asked_by: *asked_by,
            cell: cell.map(|cell| cell as f32),
        })
    }

    /// Whether a right answer to it says anything about the ranges wanted.
    fn proves(&self, wanted: &Wanted<'_>) -> bool {
        let caret = self.range.0 == self.range.1;
        let asker = match wanted.range {
            // UIKit does not ask about an empty range.
            Span::Empty => caret,
            Span::Middle | Span::Whole => !caret && self.asked_by == Asker::Uikit,
        };
        // How wide a caret may be is unknown without the cell.
        let width = self.shape != Some(Shape::Caret) || caret || self.cell.is_some();
        asker && width && wanted.shape.is_none_or(|shape| self.shape == Some(shape))
    }

    /// Why an offered place is wrong, whatever range it is for.
    fn misplaced(&self, wanted: &Wanted<'_>) -> Option<String> {
        let (offered, slack) = (&self.offered, wanted.slack);
        if !self.area.holds(offered, slack) {
            return Some("the offered place is outside the drawing area".into());
        }
        if let (Some(wanted), Some(shape)) = (wanted.shape, self.shape)
            && wanted != shape
        {
            return Some(format!(
                "yebisu offers the {shape:?}, wanted the {wanted:?}"
            ));
        }
        let mut painted = self.painted?;
        let fits = match self.shape {
            Some(Shape::Caret) if self.range.0 != self.range.1 => {
                let narrow = self.cell.is_none_or(|cell| offered.w <= cell + slack);
                narrow
                    && (offered.x - painted.x).abs() <= slack
                    && (offered.y - painted.y).abs() <= slack
            }
            _ => {
                // A caret has no width of its own, so only its place counts. Behind
                // the last cell of a row it has no cell of its own either, and that
                // last one is offered.
                if self.range.0 == self.range.1 {
                    painted.w = offered.w;
                    let edge = self.area.right();
                    if painted.x <= edge + slack {
                        painted.x = painted.x.min(edge - offered.w);
                    }
                }
                offered.near(&painted, slack)
            }
        };
        (!fits).then(|| {
            format!(
                "offered x {:.1} y {:.1} w {:.1}, drawn at x {:.1} y {:.1} w {:.1}",
                offered.x, offered.y, offered.w, painted.x, painted.y, painted.w
            )
        })
    }
}

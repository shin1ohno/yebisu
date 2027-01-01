//! Checks about marked text: its clause, where the candidate window was told
//! to go, and what became of it.
use super::{LOST_MS, Pattern, Seen, Verdict, keys::causal, stream};
use crate::event::{Event, Field, KeyPhase, Origin, Outcome, Received, Rect, Stamped, base, chord};

/// A clause that stood this long was looked at, so UIKit had to be told where
/// it is; the hand may pass over others faster than UIKit asks.
const STOOD_MS: u64 = 500;
/// A candidate window that jumps back within this time was not seen elsewhere.
const CORRECTED_MS: u64 = 400;
/// A press that both cancels a composition and reaches the terminal does so in
/// one go; the next press of a hand comes later than this.
const SAME_PRESS_MS: u64 = 60;
/// While marked text is open only the release of a key shows, within this time
/// of what its press did.
const TAP_MS: u64 = 1000;

type Clause = Option<(usize, usize)>;

fn utf16(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The part of `text` between two UTF-16 positions; `None` when one of them is
/// not between two characters.
fn slice(text: &str, start: usize, end: usize) -> Option<&str> {
    let byte = |wanted: usize| {
        let mut units = 0;
        for (index, char) in text.char_indices() {
            if units == wanted {
                return Some(index);
            }
            units += char.len_utf16();
        }
        (units == wanted).then_some(text.len())
    };
    text.get(byte(start)?..byte(end)?)
}

/// A clause that is neither the whole text nor touching its end.
fn is_middle(text: &str, clause: Clause) -> bool {
    clause.is_some_and(|(start, end)| start > 0 && start < end && end < utf16(text))
}

/// What happened to the marked text of a field, however UIKit reported it.
enum Step<'a> {
    /// The marked text is now this.
    Shown { text: &'a str, clause: Clause },
    /// It was confirmed as this and left for its field.
    Confirmed(&'a str),
    /// The input method ended it without a text.
    Cancelled,
    /// yebisu threw it away.
    Discarded(&'a str),
    /// yebisu refused marked text or a confirmation.
    Refused,
    /// Text without marked text: typed, or handed over a second time.
    Plain(&'a str),
}

fn step(event: &Event, wanted: Field) -> Option<Step<'_>> {
    Some(match event {
        Event::Mark {
            field,
            text,
            selected,
            accepted,
        } if *field == wanted => match (text.as_str(), accepted) {
            ("", _) => Step::Cancelled,
            (text, true) => Step::Shown {
                text,
                clause: *selected,
            },
            (_, false) => Step::Refused,
        },
        Event::Commit {
            field,
            text,
            composing,
            accepted,
        } if *field == wanted => match (text.as_str(), composing, accepted) {
            ("", true, _) => Step::Cancelled,
            ("", false, _) => return None,
            (_, _, false) => Step::Refused,
            (text, true, true) => Step::Confirmed(text),
            (text, false, true) => Step::Plain(text),
        },
        Event::Discard { field, why } if *field == wanted => Step::Discarded(why),
        _ => return None,
    })
}

/// The steps of one field's marked text with the events that brought them.
fn steps<'a>(seen: &Seen<'a>, field: Field) -> impl Iterator<Item = (&'a Stamped, Step<'a>)> {
    seen.events
        .iter()
        .filter_map(move |event| Some((event, step(&event.event, field)?)))
}

/// The text a host received with this event.
fn text_in(event: &Event) -> Option<String> {
    let Event::Received { what, .. } = event else {
        return None;
    };
    match what {
        Received::Text(text) => Some(text.clone()),
        Received::Key { chord: name, phase } if *phase != KeyPhase::Up => {
            stream::typed(&chord(name)).map(String::from)
        }
        _ => None,
    }
}

pub(super) fn middle_clause(seen: &Seen<'_>, field: Field) -> Verdict {
    let found = steps(seen, field)
        .any(|(_, step)| matches!(step, Step::Shown { text, clause } if is_middle(text, clause)));
    if found {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// A middle clause on the screen, while nothing about it changed.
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
pub(super) fn candidate_on_clause(
    seen: &Seen<'_>,
    slack: f32,
    after: Option<&Pattern>,
    edge: Option<f32>,
) -> Verdict {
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
        match &event.event {
            Event::Mark {
                accepted: false, ..
            } => close(&mut stood),
            Event::Mark { text, selected, .. } => {
                let same = stood
                    .last()
                    .is_some_and(|last| last.until.is_none() && Some(last.range) == *selected);
                if same && is_middle(text, *selected) {
                    continue;
                }
                close(&mut stood);
                if let Some(range) = selected.filter(|_| is_middle(text, *selected)) {
                    stood.push(Stood::new(range, event.ms));
                }
            }
            Event::Commit { .. } | Event::Discard { .. } => close(&mut stood),
            Event::Candidate {
                range,
                offered,
                painted,
                area,
            } => {
                if let Some(wrong) = misplaced(*range, offered, painted.as_ref(), area, slack) {
                    if corrected(&seen.events[index + 1..], *range, event.ms, slack) {
                        continue;
                    }
                    if seen.now < event.ms + CORRECTED_MS {
                        return Verdict::Pending;
                    }
                    return Verdict::fail(wrong, [event.seq]);
                }
                let Some(painted) = painted else { continue };
                let near = edge.is_none_or(|edge| area.right() - painted.right() <= edge);
                if let Some(last) = stood.last_mut()
                    && last.until.is_none()
                    && last.range.0 == range.0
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
fn corrected(later: &[Stamped], wanted: (usize, usize), since: u64, slack: f32) -> bool {
    later
        .iter()
        .take_while(|event| event.ms <= since + CORRECTED_MS)
        .any(|event| {
            matches!(&event.event, Event::Candidate { range, offered, painted: Some(painted), area }
                if *range == wanted
                    && misplaced(*range, offered, Some(painted), area, slack).is_none())
        })
}

/// Why an offered place is wrong, whatever range it is for. A caret has no
/// width of its own, so only its position counts.
fn misplaced(
    range: (usize, usize),
    offered: &Rect,
    painted: Option<&Rect>,
    area: &Rect,
    slack: f32,
) -> Option<String> {
    if !area.holds(offered, slack) {
        return Some("the offered place is outside the drawing area".into());
    }
    let mut painted = *painted?;
    if range.0 == range.1 {
        painted.w = offered.w;
    }
    (!offered.near(&painted, slack)).then(|| {
        format!(
            "offered x {:.1} y {:.1} w {:.1}, drawn at x {:.1} y {:.1} w {:.1}",
            offered.x, offered.y, offered.w, painted.x, painted.y, painted.w
        )
    })
}

/// The marked text was not thrown away or refused before it was confirmed. The
/// input method may empty it: a hand that deletes everything starts again.
pub(super) fn stays_marked(seen: &Seen<'_>, field: Field) -> Verdict {
    let mut open = false;
    let mut confirmed = false;
    for (event, step) in steps(seen, field) {
        match step {
            Step::Shown { .. } => open = true,
            Step::Cancelled => open = false,
            Step::Confirmed(_) => {
                confirmed |= open;
                open = false;
            }
            Step::Discarded(why) if open => {
                return Verdict::fail(format!("the marked text was dropped: {why}"), [event.seq]);
            }
            Step::Refused => {
                return Verdict::fail("marked text or its confirmation was refused", [event.seq]);
            }
            Step::Discarded(_) | Step::Plain(_) => {}
        }
    }
    if confirmed && !open {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// `across` happened `times` times over open marked text, which came out of it
/// with the same text and clause and was confirmed afterwards.
pub(super) fn survives(seen: &Seen<'_>, across: &Pattern, times: usize) -> Verdict {
    let hits = seen.hits(across);
    let mut open: Option<(&str, Clause)> = None;
    let mut crossed = 0;
    let mut confirmed = false;
    for (index, event) in seen.events.iter().enumerate() {
        if hits.contains(&index) && open.is_some() {
            crossed += 1;
        }
        let Some(step) = step(&event.event, Field::Terminal) else {
            continue;
        };
        if crossed == 0 {
            open = match step {
                Step::Shown { text, clause } => Some((text, clause)),
                _ => None,
            };
            continue;
        }
        let lost = match step {
            Step::Shown { text, clause } => {
                if open.is_some_and(|open| open != (text, clause)) && !by_hand(seen, event.ms) {
                    if seen.now < event.ms + TAP_MS {
                        return Verdict::Pending;
                    }
                    return Verdict::fail(
                        format!("the marked text became {text:?} {clause:?} by itself"),
                        [event.seq],
                    );
                }
                open = Some((text, clause));
                continue;
            }
            Step::Confirmed(_) => {
                confirmed = true;
                break;
            }
            Step::Discarded(why) => format!("the marked text was dropped: {why}"),
            Step::Cancelled => "the marked text was lost".to_owned(),
            Step::Refused => "the marked text was refused".to_owned(),
            Step::Plain(_) => "the confirmation found no marked text".to_owned(),
        };
        return Verdict::fail(lost, [event.seq]);
    }
    if times > 0 && crossed >= times && confirmed {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// Whether the hand typed around `ms`. A touch is no reason for marked text to
/// change: a hand that turns the iPad touches the glass.
fn by_hand(seen: &Seen<'_>, ms: u64) -> bool {
    seen.events.iter().any(|event| {
        event.ms.abs_diff(ms) <= TAP_MS
            && matches!(
                event.event,
                Event::Key {
                    origin: Origin::Hardware,
                    ..
                }
            )
    })
}

/// Every text yebisu threw away while it was marked, as it grew.
#[derive(Default)]
struct Dropped<'a> {
    seq: u64,
    texts: Vec<&'a str>,
    /// Text the hosts received since then.
    received: String,
    /// The hand began something new, so text may arrive again.
    fresh: bool,
}

impl Dropped<'_> {
    /// Whether what arrived since is, or holds, some of the dropped text. One
    /// character alone may be a new one.
    fn came_back(&self) -> bool {
        let last = self.texts.last().copied().unwrap_or_default();
        self.texts
            .iter()
            .any(|text| text.chars().count() > 1 && self.received.contains(text))
            || (self.received.chars().count() > 1 && last.starts_with(self.received.as_str()))
    }
}

pub(super) fn discarded(seen: &Seen<'_>, wanted: Field) -> Verdict {
    let mut marked: Vec<&str> = Vec::new();
    let mut dropped: Option<Dropped<'_>> = None;
    for event in seen.events {
        if let Some(text) = text_in(&event.event)
            && let Some(dropped) = &mut dropped
        {
            dropped.received.push_str(&text);
            if !dropped.fresh || dropped.came_back() {
                return Verdict::fail(
                    format!(
                        "{:?} arrived after {:?} was dropped",
                        dropped.received,
                        dropped.texts.last().copied().unwrap_or_default()
                    ),
                    [dropped.seq, event.seq],
                );
            }
        }
        if let (Some(dropped), true) = (&mut dropped, begins_input(&event.event)) {
            dropped.fresh = true;
        }
        match step(&event.event, wanted) {
            Some(Step::Shown { text, .. }) => marked.push(text),
            Some(Step::Discarded(_)) if !marked.is_empty() => {
                dropped = Some(Dropped {
                    seq: event.seq,
                    texts: std::mem::take(&mut marked),
                    ..Dropped::default()
                });
            }
            Some(Step::Confirmed(text) | Step::Plain(text)) => {
                if let Some(dropped) = &dropped
                    && (!dropped.fresh || dropped.texts.contains(&text))
                {
                    return Verdict::fail(
                        format!("the late confirmation {text:?} was accepted"),
                        [dropped.seq, event.seq],
                    );
                }
                marked.clear();
            }
            Some(Step::Cancelled) => marked.clear(),
            Some(Step::Discarded(_) | Step::Refused) | None => {}
        }
    }
    if dropped.is_some() {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// Something only a hand that starts anew does.
fn begins_input(event: &Event) -> bool {
    match event {
        Event::Mark { text, accepted, .. } => *accepted && !text.is_empty(),
        Event::Key {
            phase: KeyPhase::Down,
            ..
        }
        | Event::Touch { .. } => true,
        _ => false,
    }
}

/// The key ended the marked text without a text, and neither reached a host:
/// not while the text was marked and not before the key was pressed again.
pub(super) fn cancelled_by(seen: &Seen<'_>, wanted: Field, name: &str) -> Verdict {
    let name = chord(name);
    let mut open = false;
    let mut cancelled: Option<u64> = None;
    let mut key_up: Option<u64> = None;
    for event in causal(seen) {
        match step(&event.event, wanted) {
            Some(Step::Shown { .. }) => {
                open = true;
                (cancelled, key_up) = (None, None);
            }
            Some(Step::Cancelled) if open => {
                open = false;
                cancelled = Some(event.ms);
                // The input method may answer after a quick tap ended.
                key_up = key_up.filter(|up| event.ms <= up + TAP_MS);
            }
            Some(Step::Discarded(why)) if open => {
                // Whoever empties it, the text is gone; but not by this key.
                return Verdict::fail(
                    format!("yebisu dropped the marked text: {why}"),
                    [event.seq],
                );
            }
            Some(Step::Confirmed(_)) => open = false,
            _ => {}
        }
        match &event.event {
            Event::Key {
                phase,
                chord: pressed,
                outcome,
                ..
            } if base(&chord(pressed)) == base(&name) => {
                let to_terminal = *outcome == Outcome::Terminal && *phase != KeyPhase::Up;
                let same_press =
                    cancelled.is_some_and(|ms| key_up.is_none() && event.ms <= ms + SAME_PRESS_MS);
                if to_terminal && (open || same_press) {
                    return Verdict::fail(
                        format!("the {name} that cancelled also went to the terminal"),
                        [event.seq],
                    );
                }
                if to_terminal && cancelled.is_some() {
                    // The next press; what it gives is not this check's.
                    break;
                }
                if *phase == KeyPhase::Up {
                    key_up = Some(event.ms);
                }
            }
            Event::Received { .. } if open || cancelled.is_some() => {
                return Verdict::fail(
                    format!(
                        "a host received {:?}",
                        stream::line(std::slice::from_ref(event), true)
                    ),
                    [event.seq],
                );
            }
            _ => {}
        }
    }
    if cancelled.is_some() && key_up.is_some() {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// What the hosts received is what was confirmed: each confirmation whole,
/// once and in order, however the wire split it. The input method may confirm
/// a sentence in parts, so `times` is the least number of confirmations; each
/// needs its own marked text.
pub(super) fn commits_once(seen: &Seen<'_>, times: usize) -> Verdict {
    let mut confirmed: Vec<(&Stamped, &str)> = Vec::new();
    let mut wanted = String::new();
    let mut marked = false;
    for (event, step) in steps(seen, Field::Terminal) {
        let again = match step {
            Step::Shown { .. } => {
                marked = true;
                continue;
            }
            Step::Confirmed(text) => {
                let again = !marked;
                marked = false;
                wanted.push_str(text);
                confirmed.push((event, text));
                again.then_some(text)
            }
            Step::Plain(text) => {
                wanted.push_str(text);
                confirmed
                    .iter()
                    .any(|(_, earlier)| *earlier == text)
                    .then_some(text)
            }
            _ => {
                marked = false;
                continue;
            }
        };
        if let Some(text) = again {
            return Verdict::fail(
                format!("{text:?} was handed over without being marked"),
                [event.seq],
            );
        }
    }
    let mut got = String::new();
    let mut last = 0;
    for event in seen.events {
        if let Some(text) = text_in(&event.event) {
            got.push_str(&text);
            last = event.ms;
        }
    }
    if got.len() > wanted.len() && got.starts_with(&wanted) && seen.now < last + stream::JUST_NOW_MS
    {
        return Verdict::Pending;
    }
    let lost = confirmed
        .last()
        .is_some_and(|(event, _)| seen.now > event.ms.max(last) + LOST_MS);
    if got != wanted && (!wanted.starts_with(&got) || lost) {
        return Verdict::fail(
            format!("received {got:?}, confirmed {wanted:?}"),
            confirmed.iter().map(|(event, _)| event.seq),
        );
    }
    if got == wanted && times > 0 && confirmed.len() >= times {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// What was confirmed is what was marked at that moment, so the owner read
/// what the host got.
pub(super) fn confirmed_as_marked(seen: &Seen<'_>, field: Field) -> Verdict {
    let mut marked: Option<&str> = None;
    let mut confirmed = false;
    for (event, step) in steps(seen, field) {
        match step {
            Step::Shown { text, .. } => marked = Some(text),
            Step::Confirmed(text) => {
                if marked.take() != Some(text) {
                    return Verdict::fail(
                        format!("{text:?} was confirmed, but it was not the marked text"),
                        [event.seq],
                    );
                }
                confirmed = true;
            }
            _ => marked = None,
        }
    }
    if confirmed {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// An emoji, which UTF-16 splits in two.
fn is_emoji(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|char| {
            char.len_utf16() == 2
                || matches!(char, '\u{200d}' | '\u{fe0f}' | '\u{2600}'..='\u{27bf}')
        })
}

/// The text without a selected emoji clause, and where the clause began.
fn without_emoji_clause(text: &str, clause: Clause) -> Option<(String, usize)> {
    let (start, end) = clause.filter(|_| is_middle(text, clause))?;
    is_emoji(slice(text, start, end)?).then_some(())?;
    let head = slice(text, 0, start)?;
    Some((format!("{head}{}", slice(text, end, utf16(text))?), start))
}

/// An emoji clause in the middle was selected and deleted: the rest is still
/// marked, with the caret where the clause was. The input method may first
/// turn the clause back into its reading, so states in between do not count.
pub(super) fn clause_deleted(
    seen: &Seen<'_>,
    wanted: Field,
    caret: bool,
    then_edited: bool,
) -> Verdict {
    let mut target: Option<(String, usize)> = None;
    let mut deleted = false;
    let mut edited = false;
    // Marked text is open.
    let mut open = false;
    // The clause is still selected: what happens next is what the key did.
    let mut selected = false;
    for (event, step) in steps(seen, wanted) {
        let wrong = match step {
            Step::Shown { text, .. } if text.contains('\u{fffd}') => {
                format!("half an emoji is left in {text:?}")
            }
            Step::Shown { text, clause } => {
                open = true;
                selected = false;
                if deleted {
                    edited |= target.as_ref().is_some_and(|(rest, _)| rest != text);
                } else if let Some((_, start)) = target.as_ref().filter(|(rest, _)| rest == text) {
                    if caret && clause != Some((*start, *start)) {
                        return Verdict::fail(
                            format!("the caret is at {clause:?}, the clause was at {start}"),
                            [event.seq],
                        );
                    }
                    deleted = true;
                } else if let Some(found) = without_emoji_clause(text, clause) {
                    target = Some(found);
                    selected = true;
                }
                continue;
            }
            Step::Confirmed(text) | Step::Plain(text)
                if !deleted && target.as_ref().is_some_and(|(rest, _)| rest == text) =>
            {
                "the rest was confirmed instead of staying marked".to_owned()
            }
            Step::Discarded(_) | Step::Refused if open && target.is_some() => {
                "the whole composition was lost".to_owned()
            }
            Step::Cancelled if selected => "the whole composition was lost".to_owned(),
            _ => {
                open = false;
                selected = false;
                if !deleted {
                    target = None;
                }
                continue;
            }
        };
        return Verdict::fail(wrong, [event.seq]);
    }
    if deleted && (edited || !then_edited) {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

//! Checks about marked text: its clause, where the candidate window was told
//! to go, and what became of it.
use super::{Pattern, Seen, Verdict};
use crate::event::{Event, Field, Received};

fn utf16(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A clause that is neither the whole text nor touching its end.
fn is_middle(text: &str, clause: Option<(usize, usize)>) -> bool {
    clause.is_some_and(|(start, end)| start > 0 && start < end && end < utf16(text))
}

pub(super) fn middle_clause(seen: &Seen<'_>, wanted: Field) -> Verdict {
    let found = seen.events.iter().any(|event| {
        matches!(&event.event, Event::Mark { field, text, selected, accepted: true }
            if *field == wanted && is_middle(text, *selected))
    });
    if found {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// The offered place must be the painted place of the same range. A place that
/// is right only because the clause is at the end of the text proves nothing,
/// so a middle clause must have been asked for.
pub(super) fn candidate_on_clause(seen: &Seen<'_>, slack: f32) -> Verdict {
    let mut clause = None;
    let mut proved = false;
    for event in seen.events {
        match &event.event {
            Event::Mark {
                text,
                selected,
                accepted: true,
                ..
            } => {
                clause = selected.filter(|_| is_middle(text, *selected));
            }
            Event::Commit { .. } | Event::Discard { .. } => clause = None,
            Event::Candidate {
                range,
                offered,
                painted,
                area,
            } => {
                if !area.holds(offered, slack) {
                    return Verdict::fail(
                        "the offered place is outside the drawing area",
                        [event.seq],
                    );
                }
                let Some(painted) = painted else { continue };
                if !offered.near(painted, slack) {
                    return Verdict::fail(
                        format!(
                            "offered x {:.1} y {:.1}, drawn at x {:.1} y {:.1}",
                            offered.x, offered.y, painted.x, painted.y
                        ),
                        [event.seq],
                    );
                }
                proved |= clause.is_some_and(|clause| clause.0 == range.0);
            }
            _ => {}
        }
    }
    if proved {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

pub(super) fn survives(seen: &Seen<'_>, across: &Pattern) -> Verdict {
    let hits = seen.hits(across);
    let mut open: Option<(String, Option<(usize, usize)>)> = None;
    let mut crossed = false;
    let mut confirmed = false;
    for (index, event) in seen.events.iter().enumerate() {
        if hits.contains(&index) && open.is_some() {
            crossed = true;
        }
        match &event.event {
            Event::Mark {
                text,
                selected,
                accepted,
                ..
            } => {
                if crossed && !confirmed && (text.is_empty() || !accepted) {
                    return Verdict::fail("the marked text was lost", [event.seq]);
                }
                open = (!text.is_empty() && *accepted).then(|| (text.clone(), *selected));
            }
            Event::Discard { why, .. } => {
                if crossed && !confirmed {
                    return Verdict::fail(
                        format!("the marked text was dropped: {why}"),
                        [event.seq],
                    );
                }
                open = None;
            }
            Event::Commit {
                composing,
                accepted,
                ..
            } => {
                if crossed && !confirmed && !(*composing && *accepted) {
                    return Verdict::fail("the confirmation was refused", [event.seq]);
                }
                confirmed |= crossed;
                open = None;
            }
            _ => {}
        }
    }
    if crossed && confirmed {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

pub(super) fn discarded(seen: &Seen<'_>, wanted: Field) -> Verdict {
    let mut open: Option<String> = None;
    let mut dropped: Option<(u64, String)> = None;
    for event in seen.events {
        match &event.event {
            Event::Mark {
                field,
                text,
                accepted: true,
                ..
            } if *field == wanted => {
                open = (!text.is_empty()).then(|| text.clone());
            }
            Event::Discard { field, .. } if *field == wanted => {
                if let Some(text) = open.take() {
                    dropped = Some((event.seq, text));
                }
            }
            Event::Commit { .. } => open = None,
            Event::Received {
                what: Received::Text(text),
                ..
            } => {
                if let Some((seq, old)) = &dropped
                    && (text.contains(old.as_str()) || old.contains(text.as_str()))
                {
                    return Verdict::fail(
                        format!("the dropped text {old:?} arrived as {text:?}"),
                        [*seq, event.seq],
                    );
                }
            }
            _ => {}
        }
    }
    if dropped.is_some() {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

pub(super) fn commits_once(seen: &Seen<'_>, times: usize) -> Verdict {
    let commits: Vec<(u64, &str)> = seen
        .events
        .iter()
        .filter_map(|event| match &event.event {
            Event::Commit {
                text,
                composing: true,
                accepted: true,
                field: Field::Terminal,
            } => Some((event.seq, text.as_str())),
            _ => None,
        })
        .collect();
    let mut texts: Vec<(u64, &str)> = seen
        .events
        .iter()
        .filter_map(|event| match &event.event {
            Event::Received {
                what: Received::Text(text),
                ..
            } => Some((event.seq, text.as_str())),
            _ => None,
        })
        .collect();
    let mut waiting = commits.len() < times;
    for (seq, commit) in &commits {
        let Some(at) = texts.iter().position(|(_, text)| text == commit) else {
            waiting = true;
            continue;
        };
        texts.remove(at);
        if let Some((again, _)) = texts.iter().find(|(_, text)| text == commit)
            && commits.iter().filter(|(_, other)| other == commit).count() == 1
        {
            return Verdict::fail(format!("{commit:?} arrived twice"), [*seq, *again]);
        }
    }
    if commits.len() > times {
        return Verdict::fail(
            format!("{} confirmations, wanted {times}", commits.len()),
            commits.iter().map(|(seq, _)| *seq),
        );
    }
    if waiting {
        Verdict::Pending
    } else {
        Verdict::Pass
    }
}

//! How the history moves under a finger.
use super::{LOST_MS, Scrolling, Seen, Verdict};
use crate::event::{By, Event, Rect, TouchPhase};
use std::collections::{BTreeMap, BTreeSet};

/// The last step of a pan may come this long after the lift.
const LAST_STEP_MS: u64 = 100;
/// A coast is seen once it goes on for this long after the lift.
const COAST_MS: u64 = 300;
/// A finger this fast at its lift, in points a second, threw the text: then it
/// has to coast. A slower one may or may not.
const THROWN: f32 = 1000.0;
/// The speed is taken over at most this long before the lift.
const SWING_MS: u64 = 250;
/// The touch caught a coast whose last step was this fresh.
const ALIVE_MS: u64 = 100;
/// A caught coast has stopped after this long, and stays so for a second.
const STOP_MS: u64 = 100;
const STAYS_MS: u64 = 1000;
/// A finger that went this far scrolls by itself again.
const SLOP: f32 = 10.0;
/// Moves are recorded every 100 ms, so a finger may have gone this long before
/// the first move that says so.
const MOVES_MS: u64 = 150;
/// So near to an end of the history the text is at it.
const AT_THE_END: f64 = 0.1;

/// One contact from its touch to its lift.
#[derive(Clone, Copy, Debug)]
struct Contact {
    began: u64,
    seq: u64,
    from: f32,
    /// When it last was where a resting finger is, if it went further.
    went: Option<u64>,
    /// Its last recorded move before that.
    near: Option<u64>,
    /// The place before the lift, for the speed.
    swing: (u64, f32),
    lifted: Option<(u64, f32)>,
    /// It began outside the terminal.
    beside: bool,
}

impl Contact {
    /// Its speed at the lift, in points a second, positive downwards; none for a
    /// finger that rested before.
    fn speed(&self) -> f32 {
        let (Some((lifted, at)), (since, from)) = (self.lifted, self.swing) else {
            return 0.0;
        };
        let swing = lifted.saturating_sub(since).max(1);
        if swing > SWING_MS {
            return 0.0;
        }
        (at - from) * 1000.0 / swing as f32
    }
}

/// The contacts with the terminal. One that began beside it, on the sidebar for
/// example, scrolls something else.
fn contacts(seen: &Seen<'_>) -> Vec<Contact> {
    let mut all: Vec<Contact> = Vec::new();
    let mut ground = seen.before.iter().rev().find_map(|e| terminal(&e.event));
    for event in seen.events.iter().filter(|e| !e.event.is_off_the_app()) {
        ground = terminal(&event.event).or(ground);
        let Event::Touch { phase, x, y, .. } = &event.event else {
            continue;
        };
        if *phase == TouchPhase::Began {
            all.push(Contact {
                beside: ground.is_some_and(|ground| !ground.contains(*x, *y)),
                began: event.ms,
                seq: event.seq,
                from: *y,
                went: None,
                near: None,
                swing: (event.ms, *y),
                lifted: None,
            });
            continue;
        }
        let Some(contact) = all.last_mut().filter(|contact| contact.lifted.is_none()) else {
            continue;
        };
        if (y - contact.from).abs() <= SLOP {
            contact.near = Some(event.ms);
        } else {
            let near = contact.near.filter(|near| near + MOVES_MS >= event.ms);
            contact.went.get_or_insert(near.unwrap_or(event.ms));
        }
        match phase {
            TouchPhase::Moved => {
                if event.ms.saturating_sub(contact.swing.0) >= 80 {
                    contact.swing = (event.ms, *y);
                }
            }
            TouchPhase::Ended => contact.lifted = Some((event.ms, *y)),
            // iPadOS took the contact away: no lift, and no throw.
            _ => {
                all.pop();
            }
        }
    }
    all.retain(|contact| !contact.beside);
    all
}

/// Where the terminal is, when the event says so.
fn terminal(event: &Event) -> Option<Rect> {
    match event {
        Event::Geometry { terminal, .. } => Some(*terminal).filter(|ground| !ground.is_empty()),
        _ => None,
    }
}

/// A step of the history: when, how many rows towards older ones, which event.
#[derive(Clone, Copy, Debug)]
struct Step {
    ms: u64,
    rows: f64,
    seq: u64,
}

/// The hosts that were told to scroll. Herdr 2 scrolls on the iPad and tells its
/// host nothing.
fn told<'a>(seen: &Seen<'a>) -> BTreeSet<&'a str> {
    let hosts = seen.events.iter().filter_map(|event| match &event.event {
        Event::Scrolled {
            at,
            by: By::Host,
            lines: Some(_),
            ..
        } => Some(at.host.as_str()),
        _ => None,
    });
    hosts.collect()
}

/// The steps as each host was told, or as they were painted for a host that was
/// told nothing.
fn steps(seen: &Seen<'_>) -> Vec<Step> {
    let told = told(seen);
    let mut steps = Vec::new();
    let mut tops: BTreeMap<String, f64> = BTreeMap::new();
    let before = seen.before.iter().map(|event| (false, event));
    for (now, event) in before.chain(seen.events.iter().map(|event| (true, event))) {
        let Event::Scrolled { at, by, lines, top } = &event.event else {
            continue;
        };
        let rows = match (by, lines, top) {
            (By::Host, Some(lines), _) => *lines,
            (By::App, _, Some(top)) => {
                let old = tops.insert(at.to_string(), *top);
                let Some(old) = old.filter(|_| !told.contains(at.host.as_str())) else {
                    continue;
                };
                old - top
            }
            _ => continue,
        };
        if now {
            steps.push(Step {
                ms: event.ms,
                rows,
                seq: event.seq,
            });
        }
    }
    steps
}

/// Whether the text stands at the end of the history towards which it was
/// pulled, so that nothing more could come. Only the iPad's own picture says so:
/// a host that is told to scroll is told the whole way. The newest row is the
/// furthest one that was seen.
fn is_at_the_end(seen: &Seen<'_>, until: u64, older: bool) -> bool {
    let told = told(seen);
    let mut tops: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    let mut last = None;
    for event in seen.before.iter().chain(seen.events) {
        if let Event::Scrolled {
            at, top: Some(top), ..
        } = &event.event
            && event.ms <= until
            && !told.contains(at.host.as_str())
        {
            let known = tops.entry(at.to_string()).or_insert((*top, *top));
            *known = (*top, known.1.max(*top));
            last = Some(*known);
        }
    }
    last.is_some_and(|(top, newest)| {
        if older {
            top <= AT_THE_END
        } else {
            top >= newest - AT_THE_END
        }
    })
}

/// The height of a cell.
fn row(seen: &Seen<'_>) -> Option<f32> {
    let all = seen.before.iter().chain(seen.events);
    all.rev().find_map(|event| match &event.event {
        Event::Geometry {
            cell: Some(cell), ..
        } if cell.h > 0.0 => Some(cell.h),
        _ => None,
    })
}

/// How many rows each lifted contact went, towards older ones. A finger that
/// goes down pulls older rows into view.
fn pans(seen: &Seen<'_>, slack: f32) -> Vec<(Contact, f32)> {
    let Some(height) = row(seen) else {
        return Vec::new();
    };
    contacts(seen)
        .into_iter()
        .filter_map(|contact| {
            let rows = (contact.lifted?.1 - contact.from) / height;
            // A shorter one would be right with no step at all.
            (rows.abs() > slack + 1.0).then_some((contact, rows))
        })
        .collect()
}

/// Whether a contact went far enough to say anything.
pub(super) fn panned(seen: &Seen<'_>, slack: f32) -> bool {
    !pans(seen, slack).is_empty()
}

pub(super) fn judge(seen: &Seen<'_>, how: Scrolling, slack: f32) -> Verdict {
    match how {
        Scrolling::Follows => follows(seen, slack),
        Scrolling::Coasts => coasts(seen),
        Scrolling::Caught => caught(seen),
    }
}

fn follows(seen: &Seen<'_>, slack: f32) -> Verdict {
    let pans = pans(seen, slack);
    let steps = steps(seen);
    let height = row(seen).unwrap_or_default();
    let mut verdicts = Vec::new();
    for (contact, rows) in &pans {
        let lifted = contact.lifted.map_or(contact.began, |(ms, _)| ms);
        let mine = steps
            .iter()
            .filter(|step| (contact.began..=lifted + LAST_STEP_MS).contains(&step.ms));
        let went: f64 = mine.clone().map(|step| step.rows).sum();
        let wanted = f64::from(*rows);
        let fits = |went: f64| (went - wanted).abs() <= f64::from(slack);
        // After a throw the coast begins at once, and nothing tells its first
        // steps from the last one of the finger.
        let fast = contact.speed().abs() * LAST_STEP_MS as f32 / 1000.0 > slack / 2.0 * height;
        let at_the_lift = || {
            let mut so_far = 0.0;
            // The steps up to the lift, then one more each time.
            let sums = mine.clone().map(|step| {
                so_far += step.rows;
                (step.ms, so_far)
            });
            let sums: Vec<(u64, f64)> = sums.collect();
            let held = sums.iter().rev().find(|(ms, _)| *ms <= lifted);
            let late = sums.iter().filter(|(ms, _)| *ms > lifted);
            held.into_iter().chain(late).any(|(_, rows)| fits(*rows))
        };
        let right = fits(went) || (fast && at_the_lift());
        let short = went * wanted >= 0.0 && went.abs() < wanted.abs();
        if !right && short && is_at_the_end(seen, lifted + LAST_STEP_MS, wanted > 0.0) {
            continue;
        }
        verdicts.push(if right {
            if seen.now > lifted + LAST_STEP_MS {
                Verdict::Pass
            } else {
                Verdict::Pending
            }
        } else if seen.now > lifted + LOST_MS {
            Verdict::fail(
                format!("the finger went {rows:.1} rows, the text {went:.1}"),
                std::iter::once(contact.seq).chain(mine.map(|step| step.seq)),
            )
        } else {
            Verdict::Pending
        });
    }
    if verdicts.is_empty() {
        Verdict::Pending
    } else {
        Verdict::all(verdicts)
    }
}

/// The steps after the lift of `contact` and before the next touch.
fn coast(seen: &Seen<'_>, steps: &[Step], all: &[Contact], index: usize) -> (u64, u64, Vec<Step>) {
    let lifted = all[index].lifted.map_or(u64::MAX, |(ms, _)| ms);
    let next = all.get(index + 1).map_or(seen.now, |next| next.began);
    let after = steps
        .iter()
        .filter(|step| step.ms > lifted && step.ms <= next);
    (lifted, next, after.copied().collect())
}

fn coasts(seen: &Seen<'_>) -> Verdict {
    let all = contacts(seen);
    let steps = steps(seen);
    let mut coasted = false;
    for (index, contact) in all.iter().enumerate() {
        if contact.lifted.is_none() {
            continue;
        }
        let (lifted, next, after) = coast(seen, &steps, &all, index);
        let speed = contact.speed();
        let thrown = contact.went.is_some() && speed.abs() >= THROWN;
        let went: f64 = after.iter().map(|step| step.rows).sum();
        if thrown && went * f64::from(speed) < 0.0 {
            return Verdict::fail(
                "the coast goes against the finger that threw it",
                [contact.seq],
            );
        }
        let Some(last) = after.last().filter(|last| last.ms >= lifted + COAST_MS) else {
            if thrown && next > lifted + LOST_MS && !is_at_the_end(seen, next, speed > 0.0) {
                return Verdict::fail(
                    "the text stopped with the finger that threw it",
                    [contact.seq],
                );
            }
            continue;
        };
        // A coast that is still on may yet slow down.
        if next < last.ms + COAST_MS {
            continue;
        }
        let middle = lifted + (last.ms - lifted) / 2;
        let rows = |early: bool| -> f64 {
            let half = after.iter().filter(|step| (step.ms <= middle) == early);
            half.map(|step| step.rows.abs()).sum()
        };
        if rows(false) >= rows(true) {
            return Verdict::fail("the coast does not slow down", [contact.seq, last.seq]);
        }
        coasted = true;
    }
    if coasted {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

fn caught(seen: &Seen<'_>) -> Verdict {
    let all = contacts(seen);
    let steps = steps(seen);
    let mut stopped = false;
    for index in 1..all.len() {
        let (_, _, before) = coast(seen, &steps, &all, index - 1);
        let touch = &all[index];
        let alive = before
            .last()
            .is_some_and(|last| touch.began.saturating_sub(last.ms) <= ALIVE_MS);
        if !alive {
            continue;
        }
        let next = all.get(index + 1).map(|next| next.began);
        let end = [touch.went, next].into_iter().flatten().min();
        let late: Vec<u64> = steps
            .iter()
            .filter(|step| step.ms > touch.began + STOP_MS && end.is_none_or(|end| step.ms < end))
            .map(|step| step.seq)
            .collect();
        if !late.is_empty() {
            return Verdict::fail("the text went on under the finger that caught it", late);
        }
        let rests = touch.lifted.map(|(lifted, _)| lifted + STAYS_MS);
        let over = end.or(rests).is_some_and(|end| seen.now >= end);
        // A finger that goes on at once shows nothing of the stop.
        stopped |= over && end.is_none_or(|end| end > touch.began + 3 * STOP_MS);
    }
    if stopped {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

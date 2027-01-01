//! What becomes of text that yebisu threw away, and of text that was confirmed:
//! each of them may come a second time.
use super::{Step, step, steps, text_in};
use crate::{
    checks::{LOST_MS, Lack, Seen, Verdict, stream},
    event::{Event, Field, KeyPhase, LATE_IS_OPEN, Stamped},
};

/// Every text yebisu threw away while it was marked, as it grew.
#[derive(Default)]
struct Dropped<'a> {
    seq: u64,
    texts: Vec<&'a str>,
    /// Text the hosts received since then.
    received: String,
    /// The hand began something new, so text may arrive again.
    fresh: bool,
    /// The owner asked for it with Paste or Select off: whether a late
    /// confirmation is new input then is for the owner to decide.
    open: bool,
    /// New marked text was set since.
    marked: bool,
    /// What the hand confirmed since then.
    confirmed: Vec<&'a str>,
}

impl<'a> Dropped<'a> {
    fn new(event: &Stamped, why: &str, texts: Vec<&'a str>) -> Self {
        Self {
            seq: event.seq,
            texts,
            open: LATE_IS_OPEN.contains(&why),
            ..Self::default()
        }
    }

    fn last(&self) -> &'a str {
        self.texts.last().copied().unwrap_or_default()
    }

    /// Whether `text` is one of the dropped texts. A composition begins with a
    /// single letter, and a key types the same letter without one.
    fn holds(&self, text: &str) -> bool {
        self.texts.contains(&text) && !(text.len() == 1 && text.is_ascii())
    }

    /// Whether the confirmation `text` is a dropped one that came late and not
    /// what is marked `now`. The input method may confirm the beginning alone.
    fn is_late(&self, text: &str, now: Option<&&str>) -> bool {
        self.holds(text) && !now.is_some_and(|now| now.starts_with(text))
    }

    fn undecided(&self, text: &str, event: &Stamped) -> Verdict {
        Verdict::undecided(
            format!(
                "after an explicit Paste or Select off the late confirmation {text:?} was taken \
                 as new input; whether it is, the owner has to decide (dc-log-p8/p8r2-4.6)"
            ),
            [self.seq, event.seq],
        )
    }

    /// Whether what arrived since is, or holds, some of the dropped text. One
    /// character alone may be a new one.
    fn came_back(&self) -> bool {
        let last = self.last();
        self.texts
            .iter()
            .any(|text| text.chars().count() > 1 && self.received.contains(text))
            || (self.received.chars().count() > 1 && last.starts_with(self.received.as_str()))
    }
}

/// Nothing of the dropped text reached a host, and nothing at all did until the
/// hand began something new. With `same_again` the hand typed the same text
/// once more, so one copy has to come, after the new marks.
pub(in crate::checks) fn discarded(seen: &Seen<'_>, wanted: Field, same_again: bool) -> Verdict {
    let mut marked: Vec<&str> = Vec::new();
    let mut dropped: Option<Dropped<'_>> = None;
    for event in seen.events {
        if let Some(text) = text_in(&event.event)
            && let Some(dropped) = &mut dropped
        {
            dropped.received.push_str(&text);
            let early = if same_again {
                !dropped.marked
            } else {
                !dropped.fresh || dropped.came_back()
            };
            if early {
                return Verdict::fail(
                    format!(
                        "{:?} arrived after {:?} was dropped",
                        dropped.received,
                        dropped.last()
                    ),
                    [dropped.seq, event.seq],
                );
            }
        }
        if let (Some(dropped), true) = (&mut dropped, begins_input(&event.event)) {
            dropped.fresh = true;
        }
        match step(&event.event, wanted) {
            Some(Step::Shown { text, .. }) => {
                marked.push(text);
                if let Some(dropped) = &mut dropped {
                    dropped.marked = true;
                }
            }
            Some(Step::Discarded(why)) if !marked.is_empty() => {
                dropped = Some(Dropped::new(event, why, std::mem::take(&mut marked)));
            }
            Some(Step::Confirmed(text) | Step::Plain(text)) => {
                // With its own new marks the same text is a new one.
                let renewed = same_again
                    && !marked.is_empty()
                    && !dropped
                        .as_ref()
                        .is_some_and(|dropped| dropped.is_late(text, marked.last()));
                if let Some(dropped) = &mut dropped {
                    if !renewed && (!dropped.fresh || dropped.holds(text)) {
                        return if dropped.open && dropped.holds(text) {
                            dropped.undecided(text, event)
                        } else {
                            Verdict::fail(
                                format!("the late confirmation {text:?} was accepted"),
                                [dropped.seq, event.seq],
                            )
                        };
                    }
                    dropped.confirmed.push(text);
                }
                marked.clear();
            }
            Some(Step::Cancelled) => marked.clear(),
            Some(Step::Discarded(_) | Step::Refused) | None => {}
        }
    }
    match dropped {
        None => Verdict::Pending,
        Some(dropped) if same_again => copies(seen, &dropped),
        Some(_) => Verdict::Pass,
    }
}

/// Exactly one copy of the dropped text was confirmed anew and arrived.
fn copies(seen: &Seen<'_>, dropped: &Dropped<'_>) -> Verdict {
    let wanted = dropped.confirmed.concat();
    let again = dropped
        .confirmed
        .iter()
        .filter(|text| dropped.holds(text))
        .count();
    let seqs = || {
        let received = seen
            .events
            .iter()
            .filter(|event| text_in(&event.event).is_some());
        std::iter::once(dropped.seq).chain(received.map(|event| event.seq))
    };
    if again > 1 {
        return Verdict::fail(
            format!("{:?} was confirmed {again} times", dropped.last()),
            seqs(),
        );
    }
    let last = seen
        .events
        .iter()
        .rev()
        .find(|event| text_in(&event.event).is_some());
    let lost = last.is_some_and(|last| seen.now > last.ms + LOST_MS);
    if !wanted.starts_with(&dropped.received) || (lost && wanted != dropped.received) {
        return Verdict::fail(
            format!("received {:?}, confirmed {wanted:?}", dropped.received),
            seqs(),
        );
    }
    if again == 1 && wanted == dropped.received {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// What `discarded` still waits for.
pub(in crate::checks) fn lack(seen: &Seen<'_>, wanted: Field) -> Lack {
    let mut marked = false;
    let mut dropped = false;
    // What the hand confirmed since then, and whether yebisu refused some of it.
    let mut confirmed = String::new();
    let mut refused = false;
    let mut since = 0;
    for (event, step) in steps(seen, wanted) {
        match step {
            Step::Shown { .. } => marked = true,
            Step::Discarded(_) if marked => {
                (marked, dropped, refused) = (false, true, false);
                confirmed.clear();
                since = event.seq;
            }
            Step::Confirmed(text) => {
                marked = false;
                confirmed.push_str(text);
            }
            Step::Plain(text) => confirmed.push_str(text),
            // Before the new marks it is the old text, which has to be refused.
            Step::Refused => refused |= dropped && marked,
            Step::Cancelled => marked = false,
            _ => {}
        }
    }
    let after = seen.events.iter().filter(|event| event.seq > since);
    let arrived: String = after.filter_map(|event| text_in(&event.event)).collect();
    if !dropped && marked {
        Lack::Effect("the marked text was not dropped".into())
    } else if dropped && (refused || arrived != confirmed) {
        Lack::Effect("the text that was typed again did not arrive".into())
    } else {
        // All of it arrived, and it was another text than before.
        Lack::Hand
    }
}

/// Something only a hand that starts anew does.
fn begins_input(event: &Event) -> bool {
    match event {
        Event::Mark { text, accepted, .. } => *accepted && !text.is_empty(),
        Event::Key {
            phase: KeyPhase::Down,
            ..
        } => true,
        Event::Touch { .. } => !event.is_off_the_app(),
        _ => false,
    }
}

/// What the hosts received is what was confirmed: each confirmation whole,
/// once and in order, however the wire split it. The input method may confirm
/// a sentence in parts, so `times` is the least number of confirmations; each
/// needs its own marked text.
pub(in crate::checks) fn commits_once(seen: &Seen<'_>, times: usize) -> Verdict {
    let mut confirmed: Vec<(&Stamped, &str)> = Vec::new();
    let mut wanted = String::new();
    let mut marked = false;
    let mut shown: Vec<&str> = Vec::new();
    let mut dropped: Option<Dropped<'_>> = None;
    // What only the owner can decide hides nothing that is wrong either way.
    let mut open: Option<Verdict> = None;
    for (event, step) in steps(seen, Field::Terminal) {
        if let (Step::Confirmed(text) | Step::Plain(text), Some(dropped)) = (&step, &dropped)
            && dropped.is_late(text, shown.last())
        {
            if !dropped.open {
                return Verdict::fail(
                    format!("the late confirmation {text:?} of a dropped text was accepted"),
                    [dropped.seq, event.seq],
                );
            }
            open.get_or_insert_with(|| dropped.undecided(text, event));
            wanted.push_str(text);
            continue;
        }
        let again = match step {
            Step::Shown { text, .. } => {
                marked = true;
                shown.push(text);
                continue;
            }
            Step::Confirmed(text) => {
                let again = !marked;
                marked = false;
                shown.clear();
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
            Step::Discarded(why) => {
                marked = false;
                if !shown.is_empty() {
                    dropped = Some(Dropped::new(event, why, std::mem::take(&mut shown)));
                }
                continue;
            }
            Step::Cancelled | Step::Refused => {
                marked = false;
                shown.clear();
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
    if let Some(open) = open {
        open
    } else if got == wanted && times > 0 && confirmed.len() >= times {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

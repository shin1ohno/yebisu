//! Checks on a part of a gesture: one chord of nine, the time from a switch to
//! the next, a held key. Over the whole gesture a lost input and a doubled one
//! would make up for each other.
use super::{Check, Lack, Pattern, Seen, Times, Verdict, words};

/// A part by the positions of its first event and of the one behind it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    from: usize,
    to: Option<usize>,
    /// Its `until` came; always so when there is none to come.
    reached: bool,
}

impl Part {
    pub(super) fn of<'a>(&self, seen: &Seen<'a>) -> Seen<'a> {
        seen.part(self.from, self.to)
    }
    pub(super) fn holds(&self, index: usize) -> bool {
        index >= self.from && self.to.is_none_or(|to| index < to)
    }
    /// The position of `index` inside the part.
    pub(super) fn inside<'a>(&self, seen: &Seen<'a>, index: usize) -> (Seen<'a>, usize) {
        (self.of(seen), index - self.from)
    }
}

pub(super) fn parts(
    seen: &Seen<'_>,
    from: &Pattern,
    until: Option<&Pattern>,
    each: bool,
) -> Vec<Part> {
    let mut begins = seen.hits(from);
    begins.truncate(if each { usize::MAX } else { 1 });
    let ends = until.map(|until| seen.hits(until)).unwrap_or_default();
    begins
        .iter()
        .enumerate()
        .map(|(number, begin)| {
            let end = ends.iter().copied().find(|end| end > begin);
            let next = begins.get(number + 1).copied();
            let reached = end.is_some_and(|end| next.is_none_or(|next| end < next));
            Part {
                from: seen.begins_at(*begin),
                to: if reached {
                    // The event that ends the part belongs to it.
                    end.map(|end| end + 1)
                } else {
                    next.map(|next| seen.begins_at(next))
                },
                reached: reached || until.is_none(),
            }
        })
        .collect()
}

/// What a part that is over lacks.
pub(super) fn closed(seen: &Seen<'_>, checks: &[Check]) -> Verdict {
    Verdict::all(checks.iter().map(|check| match check.judge(seen) {
        Verdict::Pending => match check.lack(seen) {
            Lack::Effect(why) => Verdict::fail(why, [seen.seq(0)]),
            Lack::Hand | Lack::Unknown => Verdict::Pending,
        },
        verdict => verdict,
    }))
}

fn numbered(number: usize, of: usize, verdict: Verdict) -> Verdict {
    match verdict {
        Verdict::Fail { why, at } if of > 1 => Verdict::Fail {
            why: format!("part {} of {of}: {why}", number + 1),
            at,
        },
        verdict => verdict,
    }
}

fn never_came(until: &Pattern) -> String {
    format!("{} never came", words(until))
}

pub(super) fn judge(
    seen: &Seen<'_>,
    parts: &[Part],
    until: Option<&Pattern>,
    times: Option<Times>,
    checks: &[Check],
) -> Verdict {
    let least = match times {
        Some(Times::Exactly(least) | Times::AtLeast(least)) => least.max(1),
        None => 1,
    };
    let mut verdicts: Vec<Verdict> = parts
        .iter()
        .enumerate()
        .map(|(number, part)| {
            let view = part.of(seen);
            let verdict = match (part.to, until) {
                (None, None) => Verdict::all(checks.iter().map(|check| check.judge(&view))),
                (None, Some(_)) => {
                    // What is wrong in it already stays wrong.
                    let so_far = Verdict::all(checks.iter().map(|check| check.judge(&view)));
                    Verdict::all([so_far, Verdict::Pending])
                }
                (Some(_), Some(until)) if !part.reached => {
                    if until.is_outside() {
                        let cut = view.cut_short();
                        let so_far = Verdict::all(checks.iter().map(|check| check.judge(&cut)));
                        Verdict::all([so_far, Verdict::Pending])
                    } else {
                        Verdict::fail(never_came(until), [view.seq(0)])
                    }
                }
                (Some(_), _) => closed(&view, checks),
            };
            numbered(number, parts.len(), verdict)
        })
        .collect();
    if parts.len() < least {
        verdicts.push(Verdict::Pending);
    }
    if let Some(Times::Exactly(wanted)) = times
        && parts.len() > wanted
    {
        // `from` is the hand's: too many of them are no fault of yebisu, but
        // what went wrong in one of them is.
        verdicts.push(Verdict::undecided(
            format!("it was done {} times, wanted {wanted}", parts.len()),
            parts.iter().map(|part| seen.seq(part.from)),
        ));
    }
    Verdict::all(verdicts)
}

/// What is missing once nothing more comes: the last part is over then too.
pub(super) fn lack(
    seen: &Seen<'_>,
    parts: &[Part],
    from: &Pattern,
    until: Option<&Pattern>,
    times: Option<Times>,
    checks: &[Check],
) -> Lack {
    if parts.is_empty() {
        return Lack::of(from);
    }
    let mut found = Lack::Unknown;
    for part in parts {
        let view = part.of(seen).closed();
        let lacks = match until {
            Some(until) if !part.reached && until.is_outside() => return Lack::Hand,
            Some(until) if !part.reached => vec![Lack::Effect(never_came(until))],
            _ => checks
                .iter()
                .filter(|check| check.judge(&view) == Verdict::Pending)
                .map(|check| check.lack(&view))
                .collect(),
        };
        for lack in lacks {
            match lack {
                Lack::Hand => return Lack::Hand,
                Lack::Effect(_) if found == Lack::Unknown => found = lack,
                _ => {}
            }
        }
    }
    match times {
        // A part that gave nothing has failed, however many are still to come.
        Some(Times::Exactly(least) | Times::AtLeast(least))
            if parts.len() < least && found == Lack::Unknown =>
        {
            Lack::Hand
        }
        _ => found,
    }
}

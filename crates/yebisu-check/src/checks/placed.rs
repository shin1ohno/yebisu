//! Where a part was painted: inside something, above it, clear of it.
use super::{Pattern, Seen, Verdict};
use crate::event::{Event, Placement, Rect};
use std::collections::BTreeMap;

/// The keyboard's frame and the painted part come in two events of one frame;
/// a picture that is wrong for longer than this was seen.
const FRAME_MS: u64 = 50;

#[derive(Clone, Copy, Default)]
pub(super) struct Wanted<'a> {
    pub(super) part: &'a str,
    pub(super) inside: Option<&'a str>,
    pub(super) above: Option<&'a str>,
    pub(super) clear_of: Option<&'a str>,
    pub(super) gap: Option<f32>,
    pub(super) slack: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Standing {
    Right,
    Wrong(String),
    /// The record does not say where one of the two is.
    Unknown,
}

/// Where everything is, as the record goes on.
#[derive(Default)]
struct Ground<'a> {
    /// A part's visible rectangle, and what is wrong with it otherwise.
    parts: BTreeMap<&'a str, Result<Rect, &'static str>>,
    window: Option<Rect>,
    terminal: Option<Rect>,
    keyboard: Option<Rect>,
}

impl<'a> Ground<'a> {
    fn take(&mut self, event: &'a Event) {
        match event {
            Event::Drawn {
                part,
                rect,
                whole,
                covered,
                ..
            } => {
                let place = match rect {
                    None => Err("is not painted"),
                    Some(_) if *covered => Err("is covered"),
                    Some(rect) if !whole || rect.is_empty() => Err("is cut off"),
                    Some(rect) => Ok(*rect),
                };
                self.parts.insert(part, place);
            }
            Event::Geometry {
                width,
                height,
                terminal,
                ..
            } => {
                self.window = Some(Rect {
                    w: *width,
                    h: *height,
                    ..Rect::default()
                });
                self.terminal = Some(*terminal).filter(|terminal| !terminal.is_empty());
            }
            Event::Keyboard {
                placement, frame, ..
            } => {
                let shown = *placement != Placement::Hidden;
                self.keyboard = Some(*frame).filter(|frame| shown && !frame.is_empty());
            }
            _ => {}
        }
    }

    fn place(&self, name: &str) -> Option<Rect> {
        match name {
            "window" => self.window,
            "terminal" => self.terminal,
            "keyboard" => self.keyboard,
            name => self.parts.get(name).copied()?.ok(),
        }
    }

    fn standing(&self, wanted: &Wanted<'_>) -> Standing {
        let wrong = |why: String| Standing::Wrong(format!("{} {why}", wanted.part));
        let part = match self.parts.get(wanted.part) {
            None => return wrong("was never painted".into()),
            Some(Err(why)) => return wrong((*why).into()),
            Some(Ok(rect)) => *rect,
        };
        let mut unknown = false;
        for (name, kind) in [(wanted.inside, 0), (wanted.above, 1), (wanted.clear_of, 2)] {
            let Some(name) = name else { continue };
            let Some(other) = self.place(name) else {
                unknown = true;
                continue;
            };
            let slack = wanted.slack;
            let space = other.y - part.bottom();
            let why = match kind {
                0 if !other.holds(&part, slack) => "is not inside",
                1 if space < -slack => "reaches below the top of",
                1 if wanted.gap.is_some_and(|gap| space > gap + slack) => "ends too far above",
                2 if part.overlaps(&other, slack) => "lies over or under",
                _ => continue,
            };
            return wrong(format!("{why} {name}: {part:?}, {other:?}"));
        }
        if unknown {
            Standing::Unknown
        } else {
            Standing::Right
        }
    }
}

/// The ground before the event at `index` of the gesture.
fn ground<'a>(seen: &Seen<'a>, index: usize) -> Ground<'a> {
    let mut ground = Ground::default();
    for event in seen.before.iter().chain(&seen.events[..index]) {
        ground.take(&event.event);
    }
    ground
}

/// How it is at the end.
pub(super) fn now(seen: &Seen<'_>, wanted: &Wanted<'_>) -> Standing {
    ground(seen, seen.events.len()).standing(wanted)
}

pub(super) fn judge(
    seen: &Seen<'_>,
    wanted: &Wanted<'_>,
    given: &Pattern,
    always: bool,
) -> Verdict {
    let Some(from) = seen.first(given) else {
        return Verdict::Pending;
    };
    let last = now(seen, wanted);
    if !always {
        // It may still move to where it belongs.
        return match last {
            Standing::Right => Verdict::Pass,
            Standing::Wrong(_) | Standing::Unknown => Verdict::Pending,
        };
    }
    let mut ground = ground(seen, from);
    let mut wrong: Option<(u64, u64, String)> = None;
    let too_long = |wrong: &Option<(u64, u64, String)>, now: u64| {
        let (since, seq, why) = wrong.as_ref()?;
        (now > since + FRAME_MS).then(|| Verdict::fail(why.clone(), [*seq]))
    };
    for event in &seen.events[from..] {
        if let Some(failed) = too_long(&wrong, event.ms) {
            return failed;
        }
        ground.take(&event.event);
        wrong = match ground.standing(wanted) {
            Standing::Wrong(why) => wrong.or(Some((event.ms, event.seq, why))),
            Standing::Right | Standing::Unknown => None,
        };
    }
    match (too_long(&wrong, seen.now), last) {
        (Some(failed), _) => failed,
        (None, Standing::Right) => Verdict::Pass,
        (None, _) => Verdict::Pending,
    }
}

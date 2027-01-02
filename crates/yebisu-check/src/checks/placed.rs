//! Where a part was painted: inside something, above it, clear of it.
use super::{Pattern, Seen, Verdict};
use crate::event::{Event, Placement, Rect};
use std::collections::BTreeMap;

/// The keyboard's frame and the painted part come in two events of one frame;
/// a picture that is wrong for longer than this was seen.
const FRAME_MS: u64 = 50;

/// How a part has to lie to another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Inside,
    Above,
    ClearOf,
    Below,
    LeftOf,
    Spans,
    CentredOn,
}
pub(super) const SIDES: usize = 7;

#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub(super) part: &'a str,
    pub(super) others: [(Option<&'a str>, Side); SIDES],
    pub(super) gap: Option<f32>,
    pub(super) off: f32,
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
    /// The height of a cell, and the rows of the surface that was painted last.
    cell: Option<f32>,
    rows: Option<u16>,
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
                cell,
                ..
            } => {
                self.cell = cell.map(|cell| cell.h).or(self.cell);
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
            Event::Frame { rows, .. } => self.rows = Some(*rows),
            _ => {}
        }
    }

    fn place(&self, name: &str) -> Option<Rect> {
        match name {
            "window" => self.window,
            "terminal" => self.terminal,
            "keyboard" => self.keyboard,
            "last_row" => self.last_row(),
            name => self.parts.get(name).copied()?.ok(),
        }
    }

    /// The last row of the surface that was painted, where the terminal begins at its
    /// top.
    fn last_row(&self) -> Option<Rect> {
        let (area, high, rows) = (self.terminal?, self.cell?, self.rows?);
        Some(Rect {
            y: area.y + f32::from(rows.checked_sub(1)?) * high,
            h: high,
            ..area
        })
    }

    /// Where the part that is asked about lies, or what is wrong with it.
    fn part(&self, name: &str) -> Result<Rect, Standing> {
        let wrong = |why: &str| Standing::Wrong(format!("{name} {why}"));
        if ["window", "terminal", "keyboard", "last_row"].contains(&name) {
            return self.place(name).ok_or(Standing::Unknown);
        }
        match self.parts.get(name) {
            None => Err(wrong("was never painted")),
            Some(Err(why)) => Err(wrong(why)),
            Some(Ok(rect)) => Ok(*rect),
        }
    }

    fn standing(&self, wanted: &Wanted<'_>) -> Standing {
        let wrong = |why: String| Standing::Wrong(format!("{} {why}", wanted.part));
        let part = match self.part(wanted.part) {
            Ok(rect) => rect,
            Err(standing) => return standing,
        };
        let mut unknown = false;
        for (name, side) in wanted.others {
            let Some(name) = name else { continue };
            let Some(other) = self.place(name) else {
                unknown = true;
                continue;
            };
            let slack = wanted.slack;
            let space = other.y - part.bottom();
            let middle = |rect: &Rect| rect.x + rect.w / 2.0;
            let why = match side {
                Side::Inside if !other.holds(&part, slack) => "is not inside",
                Side::Above if space < -slack => "reaches below the top of",
                Side::Above if wanted.gap.is_some_and(|gap| space > gap + slack) => {
                    "ends too far above"
                }
                Side::ClearOf if part.overlaps(&other, slack) => "lies over or under",
                Side::Below if part.y < other.bottom() - slack => "begins above the bottom of",
                Side::LeftOf if part.right() > other.x + slack => "is not left of",
                Side::Spans if part.x > other.x + slack || part.right() < other.right() - slack => {
                    "does not reach from side to side of"
                }
                Side::CentredOn if (middle(&part) - middle(&other)).abs() > wanted.off + slack => {
                    "is not in the middle over"
                }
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

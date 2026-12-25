//! What is known about a terminal besides its screen.

use crate::model::{Event, Foreground, Gap, Moment, Record, Status};

/// How a program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub at: Moment,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub reason: String,
}

/// The latest of each fact at the player's moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub record: Option<Record>,
    pub title: Option<String>,
    pub status: Option<Status>,
    pub foreground: Option<Foreground>,
    /// Turns the program finished, as the core counts them.
    pub turns: u64,
    pub paused: bool,
    pub ended: Option<Ended>,
    /// The last loss that the recorder reported.
    pub gap: Option<Gap>,
}

/// An event that is not about the screen, with its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fact {
    pub at: Moment,
    pub seq: u64,
    pub event: Event,
}

/// Whether an event is one to know about later: what [`Facts::note`] takes,
/// and sizes, without which no keyframe can be shown.
pub(super) fn is_fact(event: &Event) -> bool {
    !matches!(
        event,
        Event::Output(_) | Event::Paint { .. } | Event::Clock(_) | Event::Compared { .. }
    )
}

impl Facts {
    /// Returns whether the event told something.
    pub(super) fn note(&mut self, at: Moment, event: &Event) -> bool {
        match event {
            Event::Record(record) => {
                let new = self.record.as_ref() != Some(record);
                self.record = Some((**record).clone());
                return new;
            }
            Event::Title(title) => self.title = Some(title.clone()),
            Event::Status(status) => self.status = status.as_deref().cloned(),
            Event::Foreground(program) => self.foreground = program.as_deref().cloned(),
            Event::Turn(turns) => self.turns = *turns,
            Event::Paused => self.paused = true,
            Event::Resumed => self.paused = false,
            Event::Gap(gap) => self.gap = Some(*gap),
            Event::Ended {
                code,
                signal,
                reason,
            } => {
                self.ended = Some(Ended {
                    at,
                    code: *code,
                    signal: *signal,
                    reason: reason.clone(),
                });
            }
            Event::Output(_)
            | Event::Paint { .. }
            | Event::Size { .. }
            | Event::Clock(_)
            | Event::Compared { .. } => return false,
        }
        true
    }
}

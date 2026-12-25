//! What is known about a terminal besides its screen.

use crate::model::{Event, Foreground, Gap, Moment, Record, Status};
use std::sync::Arc;

/// How a program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub at: Moment,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub reason: String,
}

/// The latest of each fact at the player's moment. A copy shares what is
/// long: the player keeps one for each keyframe.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub record: Option<Arc<Record>>,
    pub title: Option<Arc<str>>,
    pub status: Option<Arc<Status>>,
    pub foreground: Option<Arc<Foreground>>,
    /// Turns the program finished, as the core counts them.
    pub turns: u64,
    pub paused: bool,
    pub ended: Option<Arc<Ended>>,
    /// The last loss that the recorder reported.
    pub gap: Option<Gap>,
}

impl Facts {
    /// Returns whether the event told something.
    pub(super) fn note(&mut self, at: Moment, event: Event) -> bool {
        match event {
            Event::Record(record) => {
                let new = self.record.as_deref() != Some(&*record);
                self.record = Some(Arc::from(record));
                return new;
            }
            // A segment repeats at its start what holds; that is no news.
            Event::Title(title) => {
                let new = self.title.as_deref() != Some(title.as_str());
                self.title = Some(title.into());
                return new;
            }
            Event::Status(status) => {
                let new = self.status.as_deref() != status.as_deref();
                self.status = status.map(Arc::from);
                return new;
            }
            Event::Foreground(program) => {
                let new = self.foreground.as_deref() != program.as_deref();
                self.foreground = program.map(Arc::from);
                return new;
            }
            Event::Turn(turns) => self.turns = turns,
            Event::Paused => self.paused = true,
            Event::Resumed => self.paused = false,
            Event::Gap(gap) => self.gap = Some(gap),
            Event::Ended {
                code,
                signal,
                reason,
            } => {
                self.ended = Some(Arc::new(Ended {
                    at,
                    code,
                    signal,
                    reason,
                }));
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

//! A terminal that no viewer may join without a change of its size: on 0.1.13
//! one that has another size than the headless one after its core restarted,
//! with nobody known to type in it. Whoever joins it leaves it at the headless
//! size one day, if only by being killed. So its screen is read from time to
//! time, and everything between two looks is declared as a gap.

use super::{
    ending::{AT_ONCE, typed},
    screen::Screen,
    terminal::{Desk, Tracked},
};
use crate::core::{
    link::Reading,
    wire::{ReadText, Refusal},
};
use std::time::{Duration, Instant};
use yebisu_recall::model::{Event, PaintReason};

/// From one look to the next: after a change, and at most. One look costs the
/// core about two milliseconds, during which every program waits.
const LEAST: Duration = Duration::from_secs(2);
const MOST: Duration = Duration::from_secs(30);
/// After something else was heard of it: a status, a title.
const HEARD: Duration = Duration::from_millis(250);
/// From one look at any terminal of the core to the next.
const APART: Duration = Duration::from_millis(200);
/// How often a screen that stands still is recorded again.
const SAY: Duration = Duration::from_secs(60);
/// How long the core gets to answer.
const ANSWER: Duration = Duration::from_secs(10);

/// What is being read from the core, for all its terminals.
pub(super) struct Reads {
    pub open: usize,
    glanced: Option<Instant>,
}

impl Reads {
    pub fn new() -> Self {
        Self {
            open: 0,
            glanced: None,
        }
    }
}

pub(super) struct Aside {
    next: Instant,
    pause: Duration,
    asked: Option<Instant>,
    /// The screen as it is recorded.
    text: Option<String>,
    said: Instant,
}

impl Tracked {
    /// Watches it from outside until its size is safe to join.
    pub fn stay_aside(&mut self) {
        self.asked = None;
        self.aside.get_or_insert_with(|| Aside {
            next: Instant::now(),
            pause: LEAST,
            asked: None,
            text: None,
            said: Instant::now(),
        });
    }

    /// Something has happened in it: look soon.
    pub fn hurry(&mut self) {
        if let Some(aside) = &mut self.aside {
            aside.next = aside.next.min(Instant::now() + HEARD);
            aside.pause = LEAST;
        }
    }

    pub fn aside_tick(&mut self, desk: &mut Desk<'_>) {
        let (Some(aside), Some(core)) = (&mut self.aside, desk.core) else {
            return;
        };
        let waits = aside.asked.is_some_and(|at| at.elapsed() < ANSWER);
        let apart = desk.reads.glanced.is_none_or(|at| at.elapsed() > APART);
        if waits || aside.next > Instant::now() || !apart || desk.reads.open >= AT_ONCE {
            return;
        }
        if self.may_watch(core) {
            // The owner has changed the headless size.
            self.open(desk);
        } else if self.runs()
            && let Some(aside) = &mut self.aside
            && core.read(&self.address, Reading::Glance).is_ok()
        {
            aside.asked = Some(Instant::now());
            desk.reads.open += 1;
            desk.reads.glanced = Some(Instant::now());
        }
    }

    /// The answer to a look.
    pub fn glimpse(&mut self, desk: &mut Desk<'_>, result: Result<ReadText, Refusal>) {
        let Some(aside) = &mut self.aside else {
            return;
        };
        aside.asked = None;
        // A refusal means that it has ended, and the events say so.
        let Ok(read) = result else {
            aside.next = Instant::now() + aside.pause;
            return;
        };
        let changed = aside.text.as_ref() != Some(&read.text);
        aside.pause = if changed {
            LEAST
        } else {
            (aside.pause * 2).min(MOST)
        };
        aside.next = Instant::now() + aside.pause;
        if !changed && self.later.is_empty() && aside.said.elapsed() < SAY {
            return;
        }
        let lines: Vec<&str> = read.text.lines().collect();
        let bytes = typed(&lines);
        let mut screen = Screen::new(self.size.0, self.size.1);
        screen.feed(&bytes);
        let reason = if self.fresh {
            PaintReason::Attached
        } else {
            PaintReason::AttachedAgain
        };
        // The same screen is drawn again, too: a store keeps a gap only together
        // with the drawing after it.
        if !self.so_far(desk, Some(Event::Paint { reason, bytes })) {
            return;
        }
        if let Some(lost) = &mut self.lost {
            lost.tail = Some(screen.tail());
            self.screen = Some(screen);
        }
        if let Some(aside) = &mut self.aside {
            aside.text = Some(read.text);
            aside.said = Instant::now();
        }
    }
}

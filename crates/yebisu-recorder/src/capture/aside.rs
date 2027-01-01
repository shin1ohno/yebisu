//! A terminal that no viewer may join without a change of its size: on 0.1.13
//! one that has another size than the headless one after its core restarted,
//! with nobody known to type in it. Whoever joins it leaves it at the headless
//! size one day, if only by being killed. Its history cannot be read either: for
//! a full-screen program the core would turn the wheel to get it, and nothing
//! says beforehand that there is none.
//!
//! So its screen is read, soon after each time it printed something. What it
//! showed between two looks is not recorded, and the gap says just that:
//! [`GapCause::ScreensOnly`]. The store makes one of those that touch.

use super::{
    ending::{AT_ONCE, typed},
    overlap::Text,
    screen::Screen,
    settle::Lost,
    terminal::{Desk, Tracked},
};
use crate::core::{
    link::Reading,
    wire::{ReadText, Refusal},
};
use std::time::{Duration, Instant};
use yebisu_recall::model::{Event, GapCause, Moment, PaintReason};

/// From one look to the next: after a change, and at most.
const LEAST: Duration = Duration::from_millis(250);
const MOST: Duration = Duration::from_secs(30);
/// The same while a gap is open that the kernel can end: it knows of a write only
/// some seconds later that none came after it.
const OPEN: Duration = Duration::from_secs(if cfg!(target_os = "linux") { 4 } else { 30 });
/// From one look at any terminal of the core to the next.
const APART: Duration = Duration::from_millis(50);
/// A look takes the core up to two milliseconds, during which every program waits.
/// This many times as long nobody looks at that terminal again, and at any.
const REST: u32 = 100;
const REST_ALL: u32 = 50;
/// An answer also comes late because this host is busy for a moment. What a look costs
/// is believed to have doubled at most since the last one, so that one late answer
/// does not keep the recorder away for seconds, while many do.
const CHEAP: Duration = Duration::from_millis(1);
/// How long the core gets to answer.
const ANSWER: Duration = Duration::from_secs(10);

/// What is being read from the core, for all its terminals.
pub(super) struct Reads {
    pub open: usize,
    /// No look at any of them before this.
    next: Instant,
}

impl Reads {
    pub fn new() -> Self {
        Self {
            open: 0,
            next: Instant::now(),
        }
    }
}

pub(super) struct Aside {
    next: Instant,
    pause: Duration,
    /// The look that is under way.
    asked: Option<(Instant, Moment)>,
    /// When the last one was asked for that was answered.
    looked: Option<Moment>,
    /// What one takes the core, as far as is known.
    cost: Duration,
    /// The screen as it is recorded.
    text: Option<String>,
    /// The core will say when it prints something.
    listens: bool,
    /// By the last look nobody had written to it since the one before.
    still: bool,
}

impl Tracked {
    /// Watches it from outside until its size is safe to join.
    pub fn stay_aside(&mut self) {
        self.asked = None;
        self.aside.get_or_insert_with(|| Aside {
            next: Instant::now(),
            pause: LEAST,
            asked: None,
            looked: None,
            cost: Duration::ZERO,
            text: None,
            listens: false,
            still: false,
        });
    }

    /// It is not looked at any more, because of `cause`.
    pub fn stand_up(&mut self, cause: GapCause) {
        self.aside = None;
        if let Some(lost) = &mut self.lost
            && lost.cause == GapCause::ScreensOnly
        {
            lost.cause = cause;
        }
    }

    /// Something has happened in it: look soon.
    pub fn hurry(&mut self) {
        if let Some(aside) = &mut self.aside {
            aside.next = aside.next.min(Instant::now() + LEAST);
            aside.pause = LEAST;
        }
    }

    /// The core does not listen for output any more. `printed`: there was some.
    pub fn stirred(&mut self, printed: bool) {
        if let Some(aside) = &mut self.aside {
            aside.listens = false;
            if printed {
                aside.next = Instant::now();
                aside.pause = LEAST;
            }
        }
    }

    pub fn aside_tick(&mut self, desk: &mut Desk<'_>) {
        let (Some(aside), Some(core)) = (&mut self.aside, desk.core) else {
            return;
        };
        let now = Instant::now();
        let waits = aside.asked.is_some_and(|(at, _)| at.elapsed() < ANSWER);
        if waits || aside.next > now || desk.reads.next > now || desk.reads.open >= AT_ONCE {
            return;
        }
        if self.may_watch(core) {
            // The owner has changed the headless size.
            self.open(desk);
        } else if self.runs()
            && let Some(aside) = &mut self.aside
            && core.read(&self.address, Reading::Glance).is_ok()
        {
            aside.asked = Some((now, desk.at));
            desk.reads.open += 1;
            desk.reads.next = now + APART;
        }
    }

    /// The answer to a look.
    pub fn glimpse(&mut self, desk: &mut Desk<'_>, result: Result<ReadText, Refusal>) {
        let Some(aside) = &mut self.aside else {
            return;
        };
        let now = Instant::now();
        let asked = aside.asked.take().map_or(desk.at, |(_, at)| at);
        // A refusal means that it has ended, and the events say so.
        let Ok(read) = result else {
            aside.next = now + aside.pause;
            return;
        };
        let same = aside.text.as_ref() == Some(&read.text);
        let before = aside.looked.replace(asked);
        // By the reader's clock, for this thread may have been busy.
        let took = Duration::from_millis(desk.at.since(asked));
        aside.cost = took.min((aside.cost * 2).max(CHEAP));
        desk.reads.next = desk.reads.next.max(now + aside.cost * REST_ALL);
        aside.pause = if same {
            (aside.pause * 2).min(if aside.still { MOST } else { OPEN })
        } else {
            LEAST.max(aside.cost * REST).min(MOST)
        };
        aside.next = now + aside.pause;
        if same && !aside.listens {
            // What it prints before the core listens is seen at the next look.
            let core = desk.core;
            aside.listens = core.is_some_and(|core| core.listen(&self.address).is_ok());
        }
        let still = same && before.is_some_and(|before| self.is_still(desk, before));
        if let Some(aside) = &mut self.aside {
            aside.still = still;
        }
        if still {
            self.stood_still(desk);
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
        let paint = (!same).then_some(Event::Paint { reason, bytes });
        let nothing = before.is_none() && self.was_left_alone(desk, &mut screen);
        if !self.up_to_now(desk, nothing.then_some(0), paint) {
            return;
        }
        if let Some(lost) = &mut self.lost {
            // Whatever it was before is over and declared.
            lost.cause = GapCause::ScreensOnly;
            lost.tail = Some(screen.tail());
            self.screen = Some(screen);
        }
        if let Some(aside) = &mut self.aside {
            aside.text = Some(read.text);
        }
    }

    /// Whether the first look shows what was recorded before the interruption, and
    /// nobody has written to it since.
    fn was_left_alone(&self, desk: &Desk<'_>, screen: &mut Screen) -> bool {
        let Some(lost) = &self.lost else {
            return false;
        };
        let mut shown = Text::default();
        screen.draw(&mut shown);
        lost.tail.as_ref().is_some_and(|tail| {
            self.is_untouched(desk, tail.find(&shown), lost.cause, lost.from, u64::MAX)
        })
    }

    /// The recorder stops. What was printed since the last look is not recorded.
    pub fn last_look(&mut self, desk: &mut Desk<'_>) {
        let looked = self.aside.as_ref().and_then(|aside| aside.looked);
        if looked.is_some_and(|looked| self.is_still(desk, looked)) {
            self.stood_still(desk);
        } else if self.lost.is_some() {
            self.declare(desk);
        }
    }

    /// Nobody has written to it since the last look, so nothing is missing.
    fn stood_still(&mut self, desk: &mut Desk<'_>) {
        let Some(lost) = self.close(desk, None, None) else {
            return;
        };
        let now = desk.at.max(self.last);
        self.heard.set(now);
        self.pass_on(desk);
        self.lost = Some(Lost { from: now, ..lost });
    }
}

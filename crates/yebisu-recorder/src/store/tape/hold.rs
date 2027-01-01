//! A terminal of which nothing is stored for now: the owner paused it, or a rule
//! excludes it. It is still followed, because the core draws a screen only for
//! those who attach anew.

use super::Tape;
use crate::{
    Error, Result,
    store::{Shared, shown::Shown},
};
use yebisu_recall::model::{Event, Gap, GapCause, Moment};

/// What a paused terminal does meanwhile. None of it is stored.
pub(super) struct Hold {
    since: Moment,
    shown: Shown,
    /// Titles, states and so on, as they are now.
    missed: Vec<Event>,
    /// A rule excluded the terminal at some time since then.
    pub ruled: bool,
}

impl Hold {
    pub fn new(since: Moment, shown: &mut Shown) -> Self {
        let (cols, rows) = shown.size();
        let mut copy = Shown::new(cols, rows);
        copy.feed(since, &shown.keyframe());
        Self {
            since,
            shown: copy,
            missed: Vec::new(),
            ruled: false,
        }
    }

    pub fn is_awake(&self) -> bool {
        self.shown.is_awake()
    }

    pub fn rest(&mut self) {
        self.shown.rest();
    }

    /// What changed meanwhile and still holds. After an exclusion that is only
    /// what says nothing about the excluded place; the rest follows when it
    /// changes again.
    fn news(&mut self) -> Vec<Event> {
        let mut news = std::mem::take(&mut self.missed);
        if self.ruled {
            news.retain(|event| matches!(event, Event::Status(_) | Event::Turn(_)));
            for event in &mut news {
                if let Event::Status(Some(status)) = event {
                    status.msg.clear();
                    status.title.clear();
                }
            }
        }
        news
    }

    fn gap(&self, to: Moment) -> Event {
        Event::Gap(Gap {
            cause: GapCause::Paused,
            from: self.since,
            to: to.max(self.since),
            lines: None,
        })
    }
}

impl Tape {
    pub fn pause(&mut self, cx: &Shared, now: Moment) -> Result<()> {
        // A clock that was set back is behind the recording.
        let now = self.paced(now).max(self.cursor().at);
        if self.meta.paused.is_none() {
            self.hold(cx, now);
            self.meta.paused = self.hold.as_ref().map(|hold| hold.since);
            self.meta_stale = true;
        }
        self.try_to(cx, Self::save).map_err(|_| {
            Error::refused(
                "it is paused, but the disk did not take that: a recorder that starts anew \
                 would record it",
            )
        })
    }

    pub fn resume(&mut self, cx: &Shared, now: Moment) -> Result<()> {
        let now = self.paced(now).max(self.cursor().at);
        if self.meta.paused.take().is_some() {
            self.meta_stale = true;
            self.unhold(cx, now);
        }
        self.try_to(cx, Self::save)
    }

    /// Stores nothing from here on, whatever else fails.
    pub(super) fn hold(&mut self, cx: &Shared, now: Moment) {
        if self.hold.is_some() {
            return;
        }
        let flushed = self.flush(cx);
        self.tell_looks(cx);
        // The pause covers what the recording owed, and while no recorder runs
        // the time since the last one.
        let since = match self.owes.take() {
            Some(debt) => debt.from.max(self.named.created).min(now),
            None if self.seen => now,
            None => self.heard_since(self.cursor().at),
        };
        if flushed.is_err() || self.put(cx, since, Event::Paused).is_err() {
            self.lose(cx);
        }
        self.hold = Some(Hold::new(since, &mut self.shown));
    }

    /// Records again, from what is on the screen now. Rows that came and went
    /// in the meantime are not in it.
    pub(super) fn unhold(&mut self, cx: &Shared, now: Moment) {
        if self.meta.paused.is_some() || self.excluded {
            return;
        }
        // Into the held screen; nothing of it is stored.
        let _ = self.flush(cx);
        let Some(mut hold) = self.hold.take() else {
            return;
        };
        let (cols, rows) = hold.shown.size();
        let mut events = vec![Event::Resumed, hold.gap(now), Event::Size { cols, rows }];
        events.extend(hold.news());
        if self.seen {
            events.push(hold.shown.screen_alone());
        }
        for event in events {
            if self.put(cx, now, event).is_err() {
                self.lose(cx);
                self.owes_refusal = true;
                return;
            }
        }
    }

    /// An event of a paused terminal.
    pub(super) fn pass(&mut self, cx: &Shared, at: Moment, event: Event) -> Result<()> {
        let Some(hold) = &mut self.hold else {
            return self.put(cx, at, event);
        };
        if hold.shown.feed(at, &event) {
            self.shown.drawn = cx.steady();
        }
        match event {
            // Its end is no content, and the report needs it.
            Event::Ended { .. } => {
                let gap = hold.gap(at);
                hold.since = at;
                hold.missed.clear();
                self.put(cx, at, gap)?;
                self.put(cx, at, event)
            }
            Event::Record(_)
            | Event::Title(_)
            | Event::Status(_)
            | Event::Turn(_)
            | Event::Foreground(_) => {
                let kind = std::mem::discriminant(&event);
                hold.missed
                    .retain(|had| std::mem::discriminant(had) != kind);
                hold.missed.push(event);
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

//! Where the screens get what they show. In the app that is
//! [`crate::recordings::Recordings`]; tests put a made-up night (`fake.rs`) in
//! its place.
use crate::recordings::{
    Found, Night, Pages, Player, Recordings, State,
    pages::{Page, Turn},
    play::{Command, Picture, Stage, Timeline},
    search::Scope,
};
use std::sync::Arc;
use yebisu_recall::{
    model::{Moment, TerminalUid},
    sync::Action,
};

#[cfg(test)]
use super::fake::{Fake, FakePages, FakePlayer};

#[derive(Debug, Default)]
pub(crate) struct Feed {
    #[cfg(test)]
    pub(crate) fake: Option<Fake>,
}

/// The fake's answer in a test that has one.
macro_rules! faked {
    ($feed:expr, $fake:ident => $answer:expr) => {
        #[cfg(test)]
        if let Some($fake) = &$feed.fake {
            return $answer;
        }
    };
}

impl Feed {
    pub(super) fn state(&self, real: &Recordings) -> Arc<State> {
        faked!(self, fake => fake.state());
        real.state()
    }

    pub(super) fn request_report(&self, real: &Recordings, from: Moment, to: Moment) {
        faked!(self, fake => fake.asked(from, to));
        real.request_report(from, to);
    }

    pub(super) fn report(&self, real: &Recordings) -> Option<Arc<Night>> {
        faked!(self, fake => fake.night());
        real.report()
    }

    pub(super) fn search(&self, real: &Recordings, query: &str, scope: Scope, generation: u64) {
        faked!(self, fake => fake.search(query, scope, generation));
        real.search_in(query, scope, generation);
    }

    pub(super) fn recent(&self, real: &Recordings) -> Arc<[String]> {
        faked!(self, fake => fake.recent());
        real.recent()
    }

    pub(super) fn remember(&self, real: &Recordings, query: &str) {
        faked!(self, fake => fake.remember(query));
        real.remember(query);
    }

    pub(super) fn found(&self, real: &Recordings) -> Option<Arc<Found>> {
        faked!(self, fake => fake.found());
        real.found()
    }

    pub(super) fn player(&self, real: &Recordings, uid: TerminalUid) -> Reel {
        faked!(self, fake => Reel::Fake(fake.player(uid)));
        Reel::Real(real.player(uid))
    }

    pub(super) fn pages(&self, real: &Recordings, uid: TerminalUid) -> Book {
        faked!(self, fake => Book::Fake(fake.pages(uid)));
        Book::Real(real.pages(uid))
    }

    pub(super) fn control(
        &self,
        real: &Recordings,
        target: &str,
        uid: TerminalUid,
        action: Action,
    ) {
        faked!(self, fake => fake.control(target, uid, action));
        real.control(target, uid, action);
    }

    pub(super) fn retry(&self, real: &Recordings, target: &str) {
        faked!(self, fake => fake.retry(target));
        real.retry(target);
    }

    pub(super) fn start_over(&self, real: &Recordings) {
        faked!(self, fake => fake.start_over());
        real.start_over();
    }
}

/// One recording that plays.
#[derive(Debug)]
pub(super) enum Reel {
    Real(Player),
    #[cfg(test)]
    Fake(FakePlayer),
}

impl Reel {
    pub(super) fn uid(&self) -> TerminalUid {
        match self {
            Self::Real(player) => player.uid(),
            #[cfg(test)]
            Self::Fake(player) => player.uid(),
        }
    }

    pub(super) fn send(&self, command: Command) -> u64 {
        match self {
            Self::Real(player) => player.send(command),
            #[cfg(test)]
            Self::Fake(player) => player.send(command),
        }
    }

    pub(super) fn stage(&self) -> Stage {
        match self {
            Self::Real(player) => player.stage(),
            #[cfg(test)]
            Self::Fake(player) => player.stage(),
        }
    }

    pub(super) fn picture(&self) -> Option<Arc<Picture>> {
        match self {
            Self::Real(player) => player.picture(),
            #[cfg(test)]
            Self::Fake(player) => player.picture(),
        }
    }

    pub(super) fn timeline(&self) -> Option<Arc<Timeline>> {
        match self {
            Self::Real(player) => player.timeline(),
            #[cfg(test)]
            Self::Fake(player) => player.timeline(),
        }
    }
}

/// One recording open as text.
#[derive(Debug)]
pub(super) enum Book {
    Real(Pages),
    #[cfg(test)]
    Fake(FakePages),
}

impl Book {
    pub(super) fn send(&self, turn: Turn) -> u64 {
        match self {
            Self::Real(pages) => pages.send(turn),
            #[cfg(test)]
            Self::Fake(pages) => pages.send(turn),
        }
    }

    pub(super) fn page(&self) -> Option<Arc<Page>> {
        match self {
            Self::Real(pages) => pages.page(),
            #[cfg(test)]
            Self::Fake(pages) => pages.page(),
        }
    }
}

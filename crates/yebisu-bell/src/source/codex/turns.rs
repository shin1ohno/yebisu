//! Which programs were there when each turn began. The server tells every
//! client when a thread starts to work, long before it may ask something. That
//! alone proves no terminal: `codex queue --resume` begins a turn without one
//! (measured with 0.180.0). So a turn counts only for a thread of which
//! `openers` knows who shows it.

mod openers;

use super::{
    kept::Kept,
    seats::{Look, Seat},
    shown::Before,
};
use openers::Openers;
use std::{
    collections::{HashMap, HashSet},
    fs::Metadata,
    time::{Duration, SystemTime},
};
use tokio::sync::watch;

/// Turns followed at once. Those of more threads ask at their terminals.
const MAX_TURNS: usize = 256;
/// A server's socket that is not older than this when it is first seen: nobody
/// has come and gone there yet.
const NEW: Duration = Duration::from_millis(2_500);

/// The look at the programs when a turn began, which may still be under way.
#[derive(Clone)]
pub(super) struct Began(watch::Receiver<Option<Before>>);

impl Began {
    fn known(before: Before) -> Self {
        Self(watch::channel(Some(before)).1)
    }

    /// What `work` finds out.
    fn by(work: impl Future<Output = Before> + Send + 'static) -> Self {
        let (sender, began) = watch::channel(None);
        tokio::spawn(async move {
            let _ = sender.send(Some(work.await));
        });
        Self(began)
    }

    pub(super) async fn get(mut self) -> Before {
        match self.0.wait_for(Option::is_some).await {
            Ok(before) => before.clone().unwrap_or_else(Before::unknown),
            Err(_) => Before::unknown(),
        }
    }
}

pub(super) struct Turns {
    /// What is known of turns that had begun before this program connected.
    at_connect: Before,
    /// Threads that may be such ones, until the server has told their state.
    unread: HashSet<String>,
    /// Whether there can be others of them.
    more: bool,
    began: HashMap<String, Began>,
    openers: Openers,
}

impl Turns {
    pub(super) fn new(at_connect: Before, look: Look, kept: Kept) -> Self {
        Self {
            openers: Openers::new(at_connect.clone(), look, kept),
            at_connect,
            unread: HashSet::new(),
            more: true,
            began: HashMap::new(),
        }
    }

    /// A new thread. The one of a subagent is shown wherever its parent is.
    pub(super) fn started(&mut self, thread: &str, parent: Option<&str>) {
        match parent {
            Some(parent) => self.openers.follow(thread, parent),
            None => self.openers.started(thread),
        }
    }

    /// Another client has opened the thread.
    pub(super) fn opened(&mut self, thread: &str) {
        self.openers.opened(thread);
    }

    /// The server has put the thread away, so no terminal shows it.
    pub(super) fn closed(&mut self, thread: &str) {
        self.began.remove(thread);
        self.openers.closed(thread);
    }

    /// The server has listed these threads; `all` when there are no more.
    pub(super) fn listed(&mut self, threads: &[String], all: bool) {
        self.unread.extend(threads.iter().cloned());
        self.more = !all;
    }

    /// What the server said about a listed thread.
    pub(super) fn read(&mut self, thread: &str, works: bool) {
        self.unread.remove(thread);
        if works && !self.began.contains_key(thread) {
            self.began_earlier(thread);
        }
    }

    /// The server says that a thread works, or no longer does.
    pub(super) fn status(&mut self, thread: &str, works: bool, look: &Look) {
        let earlier = self.unread.remove(thread) || self.more;
        if !works {
            self.began.remove(thread);
        } else if self.began.contains_key(thread) {
            // It goes on.
        } else if earlier {
            self.began_earlier(thread);
        } else if self.began.len() < MAX_TURNS {
            let (look, opener) = (look(), self.openers.begins(thread));
            let began = Began::by(async move {
                match tokio::join!(look, opener.get()) {
                    (Some(now), opener) => Before::beginning(now).after(opener),
                    (None, _) => Before::unknown(),
                }
            });
            self.began.insert(thread.to_owned(), began);
        }
    }

    pub(super) fn began(&self, thread: &str) -> Began {
        let began = self.began.get(thread).cloned();
        began.unwrap_or_else(|| Began::known(Before::unknown()))
    }

    fn began_earlier(&mut self, thread: &str) {
        let began = Began::known(self.at_connect.clone());
        self.began.insert(thread.to_owned(), began);
    }
}

/// The programs seen since a server started. The first terminal starts it and
/// can begin a turn before this program connects.
#[derive(Default)]
pub(super) struct Birth(Option<(SystemTime, Vec<Seat>)>);

impl Birth {
    /// Once per look for the server; `socket` is what the system says of it.
    pub(super) async fn watch(&mut self, socket: &Metadata, look: &Look) {
        let Ok(made) = socket.modified() else {
            return;
        };
        let known = matches!(&self.0, Some((of, _)) if *of == made);
        if !known {
            // An older one had clients that nobody here has seen.
            let is_new = made.elapsed().is_ok_and(|age| age <= NEW);
            self.0 = is_new.then_some((made, Vec::new()));
        }
        let Some((_, seen)) = &mut self.0 else { return };
        match look().await {
            Some(now) => {
                let new = |seat: &Seat| !seen.iter().any(|old| old.is(seat));
                let new: Vec<Seat> = now.into_iter().filter(new).collect();
                seen.extend(new);
            }
            None => self.0 = None,
        }
    }

    /// What is known when this program connects to the server.
    pub(super) fn before(&mut self) -> Before {
        let seen = self.0.take().map(|(_, seats)| Before::beginning(seats));
        seen.unwrap_or_else(Before::unknown)
    }
}

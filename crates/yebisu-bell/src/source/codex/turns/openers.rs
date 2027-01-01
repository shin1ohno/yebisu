//! Which programs show each thread, from one turn to the next. A terminal that
//! begins or opens a thread gives a sign that every client hears. Nobody hears
//! it close, so the programs of that sign are kept, and whether they are still
//! there says whether the next turn can have been begun at a terminal.

use super::{Before, Began, Kept, Look, MAX_TURNS, Seat};
use crate::source::codex::shown::{Proof, Shown};
use std::{collections::HashMap, path::Path, sync::Arc, time::Duration};
use tokio::{sync::watch, task::JoinHandle, time::Instant};

/// A turn that follows the opening of its thread this soon may be the work of
/// `codex queue --resume`, which takes 7 ms for both. A person has to write
/// first.
const AT_ONCE: Duration = Duration::from_secs(2);

struct Opener {
    who: Began,
    since: Instant,
}

pub(super) struct Openers {
    at_connect: Before,
    look: Look,
    kept: Kept,
    /// The programs that were there at the last sign, or when this program
    /// connected. One that came since gave the next sign.
    last: Option<JoinHandle<Option<Vec<Seat>>>>,
    threads: HashMap<String, Opener>,
}

impl Openers {
    pub(super) fn new(at_connect: Before, look: Look, kept: Kept) -> Self {
        Self {
            at_connect,
            last: Some(tokio::spawn(look())),
            look,
            kept,
            threads: HashMap::new(),
        }
    }

    /// A terminal has begun the thread. No other program does (0.180.0).
    pub(super) fn started(&mut self, thread: &str) {
        self.sign(thread, true);
    }

    /// Somebody has opened a thread that was there.
    pub(super) fn opened(&mut self, thread: &str) {
        self.sign(thread, false);
    }

    /// Whoever shows `other` shows this one as well.
    pub(super) fn follow(&mut self, thread: &str, other: &str) {
        let who = self.who(other);
        self.insert(thread, who);
    }

    pub(super) fn closed(&mut self, thread: &str) {
        self.threads.remove(thread);
        self.kept.keep_openers(thread, None);
    }

    /// A turn begins. Returns who may have begun it, if one of them is there.
    pub(super) fn begins(&mut self, thread: &str) -> Began {
        let Some(opener) = self.threads.get_mut(thread) else {
            return self.who(thread);
        };
        let at_once = opener.since.elapsed() < AT_ONCE;
        let (who, kept) = (opener.who.clone(), self.kept.clone());
        let name = thread.to_owned();
        opener.who = Began::by(async move {
            let who = who.get().await;
            match who.proof {
                Proof::Opening if at_once => Before::unproven(who.seats),
                Proof::Opening => {
                    kept.keep_openers(&name, Some(&who.seats));
                    Before::beginning(who.seats)
                }
                _ => who,
            }
        });
        opener.who.clone()
    }

    fn who(&self, thread: &str) -> Began {
        if let Some(opener) = self.threads.get(thread) {
            return opener.who.clone();
        }
        // All terminals of a server that is new were seen. Those of an older
        // one are known from the file, or not at all.
        let kept = || self.kept.openers(thread).map(Before::beginning);
        Began::known(match self.at_connect.proof {
            Proof::None => kept().unwrap_or_else(Before::unknown),
            _ => self.at_connect.clone(),
        })
    }

    fn insert(&mut self, thread: &str, who: Began) {
        if self.threads.len() < MAX_TURNS || self.threads.contains_key(thread) {
            let since = Instant::now();
            self.threads
                .insert(thread.to_owned(), Opener { who, since });
        }
    }

    fn sign(&mut self, thread: &str, is_new: bool) {
        let (sender, who) = watch::channel(None);
        let known = self.who(thread);
        let (last, look) = (self.last.take(), Arc::clone(&self.look));
        let (kept, name) = (self.kept.clone(), thread.to_owned());
        // One after the other, so that nobody is taken for the giver of two.
        self.last = Some(tokio::spawn(async move {
            let before = match last {
                Some(last) => last.await.ok().flatten(),
                None => None,
            };
            let now = look().await;
            let opener = match &now {
                Some(now) => opener(&name, before.as_deref(), now, known, is_new).await,
                None => Before::unknown(),
            };
            if opener.proof != Proof::Opening {
                let sure = opener.proof != Proof::None;
                kept.keep_openers(&name, sure.then_some(&opener.seats));
            }
            let _ = sender.send(Some(opener));
            now.or(before)
        }));
        self.insert(thread, Began(who));
    }
}

/// Who gave the sign, `before` and `now` being the programs around it.
async fn opener(
    thread: &str,
    before: Option<&[Seat]>,
    now: &[Seat],
    known: Began,
    is_new: bool,
) -> Before {
    let has_come =
        |seat: &&Seat| before.is_some_and(|before| !before.iter().any(|old| old.is(seat)));
    let came: Vec<Seat> = now.iter().filter(has_come).cloned().collect();
    if !came.is_empty() {
        return Before::beginning(came);
    }
    if is_new {
        return Before::beginning(now.to_vec());
    }
    // It was opened from within one that runs already, or without a terminal.
    let known = known.get().await;
    if known.shown(thread, Path::new(""), now) == Shown::Surely {
        known
    } else {
        Before::opening(now.to_vec())
    }
}

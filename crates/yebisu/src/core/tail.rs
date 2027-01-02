//! The last words of a terminal that is not open, for an agent whose status
//! report has none.
//!
//! As `ask.rs` does, a thread attaches as an observer, which never resizes
//! the program, reads one screen and lets go. A thread exists only while
//! something is wanted, reads one terminal at a time, and what it read is
//! kept until the agent reports something else (`mark`).
//!
//! Terminal text is untrusted: `ask::rows` cuts it and drops control
//! characters.
use super::ask;
use sheprd_backend::{Role, SurfaceUpdate, Terminal as _};
use sheprd_core_client::CoreBackend;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Terminals waiting to be read, over every host.
const WANTED: usize = 128;
/// Terminals whose words are kept.
const KEPT: usize = 512;
/// A last line shorter than this is shown with the line above it.
const SHORT: usize = 16;

/// A connection: the host and its link generation.
type Link = (String, u64);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    link: Link,
    address: String,
    /// What the agent reported when its words were wanted.
    mark: u64,
}

#[derive(Default)]
struct Slots {
    wanted: VecDeque<Key>,
    read: BTreeMap<Key, String>,
    /// Connections a thread reads now.
    busy: BTreeSet<Link>,
}

/// The words read so far, latest state only.
#[derive(Clone, Default)]
pub(crate) struct Tails(Arc<Mutex<Slots>>);

impl std::fmt::Debug for Tails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Tails")
            .field(&self.lock().read.len())
            .finish()
    }
}

impl Tails {
    fn lock(&self) -> MutexGuard<'_, Slots> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next terminal of `link` to read, or the end of its thread.
    fn next(&self, link: &Link) -> Option<Key> {
        let mut slots = self.lock();
        let at = slots.wanted.iter().position(|key| key.link == *link);
        match at {
            Some(at) => slots.wanted.remove(at),
            None => {
                slots.busy.remove(link);
                None
            }
        }
    }
}

/// The last line that says something. Prompts, borders and empty lines do
/// not; a very short line brings the one above it.
fn last_words(rows: &[String]) -> String {
    let border = |c: char| c.is_whitespace() || ('\u{2500}'..='\u{259f}').contains(&c);
    let mut said = rows
        .iter()
        .rev()
        .map(|row| row.trim_matches(border))
        .filter(|row| {
            !row.starts_with(['›', '❯', '>', '$', '%', '?'])
                && row.chars().filter(|c| c.is_alphanumeric()).count() > 1
        });
    let Some(last) = said.next() else {
        return String::new();
    };
    match said.next() {
        Some(above) if last.chars().count() < SHORT => format!("{above} · {last}"),
        _ => last.to_owned(),
    }
}

fn read(backend: &CoreBackend, address: &str) -> crate::Result<String> {
    let (mut terminal, _) = ask::attach(backend, address, Role::Observer)?;
    let start = Instant::now();
    while start.elapsed() < ask::PAINT {
        for update in terminal.next(Duration::from_millis(50))? {
            if let SurfaceUpdate::Frame(frame) = update {
                return Ok(last_words(&ask::rows(&frame)));
            }
        }
    }
    Ok(String::new())
}

impl super::Session {
    /// The last words of the terminal `address`, read once for each `mark`.
    /// `None` until they were read; the read never runs on this thread.
    pub(crate) fn tail(
        &self,
        tails: &Tails,
        generation: u64,
        address: &str,
        mark: u64,
    ) -> Option<String> {
        let link = (self.host.clone(), generation);
        let key = Key {
            link: link.clone(),
            address: address.to_owned(),
            mark,
        };
        let backend = self.connection.get()?.clone();
        {
            let mut slots = tails.lock();
            if let Some(words) = slots.read.get(&key) {
                return Some(words.clone());
            }
            if !slots.wanted.contains(&key) && slots.wanted.len() < WANTED {
                slots.wanted.push_back(key);
            }
            if !slots.busy.insert(link.clone()) {
                return None;
            }
        }
        let (shared, inbox, own) = (tails.clone(), self.inbox.clone(), link.clone());
        let started = std::thread::Builder::new()
            .name("yebisu-core-tails".into())
            .spawn(move || {
                while let Some(key) = shared.next(&own) {
                    // It ended meanwhile, or the link is gone: no words.
                    let words = read(&backend, &key.address).unwrap_or_default();
                    let mut slots = shared.lock();
                    if slots.read.len() >= KEPT {
                        slots.read.clear();
                    }
                    slots.read.insert(key, words);
                    drop(slots);
                    ask::mark(&inbox);
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "Herdr 2 last words");
            tails.lock().busy.remove(&link);
        }
        None
    }
}

#[cfg(test)]
#[path = "tail_tests.rs"]
mod checks;

//! The names and repositories of the document's folders, asked for on a
//! thread of its own: a host whose git or disk hangs delays neither the
//! document's reads and writes nor the list (herdr-app issue 857). Until an
//! answer comes the rows are as without one. Each question is one ssh command
//! that runs git once per folder, so a folder that was answered for is never
//! asked about again on one connection (issues 549 and 1561).
use super::super::herdr_doc::View;
use crate::shell::herdr2_frame::names::{Answer, Names, Tree};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Names `folders` on a host; `None` when the call failed. The last argument
/// says that nobody waits for the answer any more.
pub(crate) type Namer = Box<dyn Fn(&str, &[String], &dyn Fn() -> bool) -> Option<Answer> + Send>;
/// How long the thread rests between two calls, and between two looks for a
/// folder to ask about again.
const REST: Duration = Duration::from_secs(1);

/// The application's namer. `None` in host tests and in the Simulator QA
/// mode, which have no host to ask.
pub(super) fn host_namer() -> Option<Namer> {
    #[cfg(all(target_os = "ios", not(test)))]
    if !(cfg!(target_abi = "sim") && std::env::var_os("YEBISU_CORE_QA").is_some()) {
        return Some(Box::new(|host, folders, stopped| {
            crate::shell::herdr2_frame::names::ask(host, folders, stopped)
        }));
    }
    None
}

/// The folders of the document's spaces, each once: an unnamed space shows
/// its folder's name, and a named one stands under its repository too.
pub(super) fn folders_of(view: &View) -> BTreeSet<String> {
    let folders = view.spaces.iter().map(|space| space.folder.clone());
    folders.filter(|folder| !folder.is_empty()).collect()
}

type Known = (BTreeMap<String, String>, BTreeMap<String, Tree>);

#[derive(Default)]
struct Slots {
    /// The latest folders of the document.
    want: BTreeSet<String>,
    known: Known,
}

#[derive(Default)]
struct Shared {
    slots: Mutex<Slots>,
    wake: Condvar,
    news: AtomicBool,
    stop: AtomicBool,
}

/// The running thread. Dropping it ends the thread after the call in flight,
/// which is cancelled; it is not waited for.
pub(super) struct FolderWatch(Arc<Shared>);

impl FolderWatch {
    pub(super) fn start(host: &str, namer: Namer) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let own = shared.clone();
        let host = host.to_owned();
        std::thread::Builder::new()
            .name("yebisu-core-folders".into())
            .spawn(move || {
                let mut names = Names::default();
                while !own.stop.load(Ordering::Acquire) {
                    let want = own.slots().want.clone();
                    let stopped = || own.stop.load(Ordering::Acquire);
                    let asked = Cell::new(false);
                    let call = |folders: &[String]| {
                        asked.set(true);
                        namer(&host, folders, &stopped)
                    };
                    names.step(&want, Instant::now(), call);
                    let mut slots = own.slots();
                    let known = (names.known().clone(), names.trees().clone());
                    if slots.known != known {
                        slots.known = known;
                        own.news.store(true, Ordering::Release);
                    }
                    // After a call it rests, whatever the document wants by then.
                    let rest = own.wake.wait_timeout_while(slots, REST, |slots| {
                        !stopped() && (asked.get() || slots.want == want)
                    });
                    drop(rest.unwrap_or_else(PoisonError::into_inner));
                }
            })?;
        Ok(Self(shared))
    }

    /// The document's folders now.
    pub(super) fn want(&self, folders: BTreeSet<String>) {
        let mut slots = self.0.slots();
        if slots.want != folders {
            slots.want = folders;
            self.0.wake.notify_one();
        }
    }

    /// Whether an answer came since the last call.
    pub(super) fn news(&self) -> bool {
        self.0.news.swap(false, Ordering::AcqRel)
    }

    pub(super) fn known(&self) -> Known {
        self.0.slots().known.clone()
    }
}

impl Shared {
    fn slots(&self) -> std::sync::MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for FolderWatch {
    fn drop(&mut self) {
        // Under the lock, so the thread is either before its check or waits.
        let slots = self.0.slots();
        self.0.stop.store(true, Ordering::Release);
        drop(slots);
        self.0.wake.notify_one();
    }
}

#[cfg(test)]
#[path = "herdr_doc_names_tests.rs"]
mod tests;

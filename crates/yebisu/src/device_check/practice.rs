//! Hosts inside the app that the session types into: a Herdr 1 and a Herdr 2
//! server end on a socket pair, behind the same client crates as a real host.
//!
//! A practice host has a reserved address, so the app treats it as a saved
//! host (the host list, reconnect, host switch, launch restore) and only the
//! last step, the dial, ends here. What the app asks a host over SSH beside
//! the dial (Herdr's key file, which spaces answer, open ports) has no answer
//! here: the address never resolves, so it fails as on a host without SSH.
//!
//! # What a host records
//!
//! Input as it was decoded from the wire (`Event::Received`): text, keys,
//! pastes and images; what has no name is `Raw`, also a key report that the
//! program never asked for. `at` is `h1/p1`; a Herdr 1 popup is `popup`, one
//! that replaces another `popup2`. `bytes` are those of Herdr 2's wire; Herdr
//! 1 hands keys over by name. `link` is the connection it came over, the count
//! that `attach` names.
//!
//! Commands (`Event::Request`) by their wire names: on Herdr 1 `pane.split`,
//! `tab.focus` and the like with the pane, tab or workspace as the target; on
//! Herdr 2 `terminal.run`, `terminal.kill`, `terminal.attach` and `doc.set`.
//! Their arguments are `direction`, `label`, `mode`, `query` and `offset` on
//! Herdr 1, and `columns`, `rows` and `history` wherever a size or a history is
//! asked for. What has no method on the wire is `attach` (with `link`) and
//! `detach` (the connection), `resize`, `focus` and `blur` on Herdr 1,
//! `terminal.detach`, `terminal.resize`, `terminal.focus` and `terminal.blur` on
//! Herdr 2. A wheel turn that scrolls Herdr 1's own view is `pane.wheel`: no
//! program got it. That and `pane.scroll` are also `Event::Scrolled`. Lists and
//! document reads, which the app repeats by itself, are left out.
//!
//! Acts (`Event::Host`) as they take effect: `focus_pane p2`, `popup`,
//! `popup off`, `delay 800`, `let_go`, `refuse`, `drop`, `restore`, `restart`,
//! `incompatible`, `incompatible off`, `report_keys`, `report_keys off`,
//! `shell cat`, `print` (`print on p2` in a named pane), `indent 24`, `arrange`,
//! `agent p1 working`, `fault burst`, and `open` at a gesture's start. One that
//! could not be done, also for want of a program in front, is
//! `failed focus_pane p9`.
//!
//! What a host does by itself: `answered pane.split` or `refused pane.split`,
//! `sent snapshot` on Herdr 1, `notified finished`, `withheld finished` while
//! somebody looks at the agent's tab, and `block` with the place of a text that
//! was printed to be selected, again whenever that place changes.
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex, OnceLock, PoisonError, Weak},
    time::Duration,
};
use yebisu_check::catalog::{Act, FaultKind, Row, Where};

mod arrange;
mod chord;
mod decode;
mod herdr1;
mod herdr2;
mod host;
mod line;
pub(crate) mod marks;
mod orders;
mod pages;
mod pane;
mod screen;
mod shared;
mod shell;
use arrange::{Plan, State};
use host::{Dialed, Host};
/// What the addresses of the practice pages begin with, and what the one behind other
/// words shows.
pub(crate) use pages::BASE as PAGES;
use pages::Pages;
pub(crate) use shared::Mark;
use shared::Shared;
pub(crate) use shell::print::LABEL as PAGE_LABEL;

/// The reserved domain; `.invalid` never resolves (RFC 2606).
const DOMAIN: &str = "@practice.invalid";
/// `h1c` is for a host that yebisu was never connected to.
const HERDR1: &[&str] = &["h1", "h1b", "h1c"];
const HERDR2: &[&str] = &["h2", "h2b"];

/// The practice host behind an address, or `None` for a real one.
pub(crate) fn name(address: &str) -> Option<&str> {
    address.strip_suffix(DOMAIN)
}

/// The address the app saves and shows for the practice host `name`.
pub(crate) fn address(name: &str) -> String {
    format!("{name}{DOMAIN}")
}

/// The longest a dial may be held back: a link that takes longer is no slow one.
const SLOWEST: u64 = 60_000;

/// The addresses of every practice host, running or not.
pub(crate) fn addresses() -> impl Iterator<Item = String> {
    HERDR1.iter().chain(HERDR2).map(|name| address(name))
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("a practice host starts with {0}")]
    Arrangement(&'static str),
    #[error("the practice host {0} is busy")]
    Busy(String),
    #[error("a practice connection failed: {0}")]
    Io(#[from] io::Error),
    #[error("a Herdr 1 answers no image")]
    NoAnswer,
    #[error("no software keyboard leaves a row of the terminal free beside it")]
    NoKeyboard,
    #[error("no practice host runs outside a device session")]
    NotRunning,
    #[error("the practice pages cannot be served: {0}")]
    Pages(#[source] io::Error),
    #[error("{0} is no Herdr prefix")]
    Prefix(String),
    #[error("Herdr 2 has no space {0} on a practice host")]
    Session(String),
    #[error("a practice host holds a dial or an answer back for a minute at most")]
    SlowDial,
    #[error("no agent has the state {0}")]
    State(String),
    #[error("Herdr 2 has no {0} on its hosts")]
    Unsupported(&'static str),
    #[error("the practice host {0} is not reachable")]
    Unreachable(String),
    #[error("there is no practice host {0} for this Herdr")]
    Unknown(String),
}

struct Known {
    host: Host,
    shared: Shared,
}

struct Running {
    hosts: BTreeMap<&'static str, Known>,
    /// Listens from the first act on that prints a link to it.
    pages: OnceLock<Pages>,
}

/// The running hosts. The last clone to go ends them and their connections.
#[derive(Clone)]
pub(crate) struct Practice(Arc<Running>);

/// The hosts the dial hooks reach. Weak, so they end with their session.
static RUNNING: Mutex<Weak<Running>> = Mutex::new(Weak::new());
/// The hosts of a session that a window keeps alive although it closes: on a Mac
/// the app opens it again, and finds its programs as it left them.
static KEPT: Mutex<Option<Practice>> = Mutex::new(None);

impl Practice {
    /// Starts the hosts and lets the app dial them. A host whose thread could
    /// not start is missing: dialing it fails.
    pub(crate) fn start() -> Self {
        let mut hosts = BTreeMap::new();
        for name in HERDR1.iter().chain(HERDR2).copied() {
            let shared = Shared::default();
            let host = if HERDR1.contains(&name) {
                Host::start(name, herdr1::Herdr1::new(name, shared.clone()))
            } else {
                Host::start(name, herdr2::Herdr2::new(name, shared.clone()))
            };
            match host {
                Ok(host) => {
                    hosts.insert(name, Known { host, shared });
                }
                Err(error) => tracing::warn!(%error, name, "practice host"),
            }
        }
        let pages = OnceLock::new();
        let practice = Self(Arc::new(Running { hosts, pages }));
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(&practice.0);
        practice
    }

    /// The hosts of the session that runs in this process, and whether they
    /// were started for it just now. They stay until [`end`].
    pub(crate) fn keep() -> (Self, bool) {
        let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(practice) = &*kept {
            return (practice.clone(), false);
        }
        let practice = Self::start();
        *kept = Some(practice.clone());
        (practice, true)
    }

    fn running() -> Result<Self, Error> {
        let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        running.upgrade().map(Self).ok_or(Error::NotRunning)
    }

    /// Has a host do `act` and returns at once; the host records it as it
    /// takes effect. `false` for an act that is the app's own, or also its own.
    pub(crate) fn act(&self, act: &Act) -> crate::Result<bool> {
        // A selection is the app's, of what the host printed.
        let host = act.host().filter(|_| !matches!(act, Act::Select { .. }));
        let Some(host) = host else {
            return Ok(false);
        };
        if let Some(error) = unable(act) {
            return Err(error.into());
        }
        let known = self.0.hosts.get(host);
        let known = known.ok_or_else(|| Error::Unknown(host.to_owned()))?;
        if let Act::Open { prefix, away, .. } = act {
            known.shared.set_prefix(prefix.as_deref());
            known.shared.opening(*away);
        }
        if let Act::Fault {
            kind: FaultKind::Silent,
            ..
        } = act
        {
            known.shared.silence();
        }
        if let Act::Open { .. } | Act::Arrange { .. } = act {
            known.shared.await_start();
        }
        if prints_a_page(act) {
            self.serve_pages().map_err(Error::Pages)?;
        }
        if !known.host.act(placed(act)?) {
            return Err(Error::Busy(host.to_owned()).into());
        }
        // The host is at a gesture's start; showing it is the app's.
        Ok(!matches!(act, Act::Open { .. }))
    }

    fn serve_pages(&self) -> io::Result<()> {
        if self.0.pages.get().is_none() {
            // Only the session's thread gets here; another's would end at once.
            drop(self.0.pages.set(Pages::start()?));
        }
        Ok(())
    }

    /// The app's end of a new connection to the running host `name`.
    /// A slow dial does not hold the hosts: they end with their session.
    fn connect(name: &str, kind: &[&str]) -> Result<std::os::unix::net::UnixStream, Error> {
        let dialed = Self::running()?.dial(name, kind)?;
        Ok(dialed.wait())
    }

    /// The app's end of a connection to `name`, if it is one of `kind`.
    fn dial(&self, name: &str, kind: &[&str]) -> Result<Dialed, Error> {
        let host = self.0.hosts.get(name).filter(|_| kind.contains(&name));
        let host = host.ok_or_else(|| Error::Unknown(name.to_owned()))?;
        host.host
            .dial()?
            .ok_or_else(|| Error::Unreachable(name.to_owned()))
    }
}

/// Ends the hosts that [`Practice::keep`] kept.
pub(crate) fn end() {
    let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(kept);
}

/// What the Herdr config file of the practice host `name` holds, or `None`
/// without one.
pub(crate) fn config(name: &str) -> Result<Option<String>, Error> {
    let practice = Practice::running()?;
    let host = practice.0.hosts.get(name);
    let host = host.ok_or_else(|| Error::Unknown(name.to_owned()))?;
    Ok(host.shared.profile())
}

/// Whether the `open` just asked for starts the Herdr 2 core `name` again,
/// because its terminals or its document were not those of the start any more.
/// Its connections end with it.
pub(crate) fn starts_again(name: &str) -> bool {
    of(name, |shared| shared.replaced()).unwrap_or_default()
}

/// Whether the `open` just asked for leaves the host away: no dial is answered.
pub(crate) fn is_away(name: &str) -> bool {
    of(name, Shared::away).unwrap_or_default()
}

/// Whether the host hung before the `open` just asked for. yebisu may still take
/// that connection for a good one.
pub(crate) fn was_silent(name: &str) -> bool {
    of(name, Shared::was_silent).unwrap_or_default()
}

/// Whether what the app knows of the host, which `seen` compares with a mark, is
/// as new as the last `open` or `arrange`. True of a host that runs elsewhere.
pub(crate) fn is_current(name: &str, seen: impl FnOnce(&Mark) -> bool) -> bool {
    let current = of(name, |shared| {
        shared.start().is_some_and(|mark| seen(&mark))
    });
    current.unwrap_or(true)
}

/// Whether the program in `pane` of the practice host asked for every key as a
/// key; `None` when no such host runs.
pub(crate) fn reports_keys(name: &str, pane: &str) -> Option<bool> {
    of(name, |shared| shared.reports(pane))
}

fn of<T>(name: &str, ask: impl FnOnce(&Shared) -> T) -> Option<T> {
    let practice = Practice::running().ok()?;
    let host = practice.0.hosts.get(name)?;
    Some(ask(&host.shared))
}

/// The text of a named block, as `block NAME` prints it.
#[cfg(test)]
pub(super) fn block(name: &str) -> Option<String> {
    shell::print::block(name)
}

/// `act` with the row that only the app knows: the one beside its keyboard.
fn placed(act: &Act) -> Result<Act, Error> {
    let mut act = act.clone();
    if let Act::Print {
        at: Some(Where { row, .. }),
        ..
    } = &mut act
        && *row == Row::BesideKeyboard
    {
        let free = super::recorder::row_beside_keyboard(shell::print::ROOM);
        *row = Row::At(free.ok_or(Error::NoKeyboard)?);
    }
    Ok(act)
}

/// Whether `act` prints an address of [`pages`].
fn prints_a_page(act: &Act) -> bool {
    match act {
        Act::Shell { line, .. } => {
            let mut words = line.split_whitespace();
            match words.next() {
                Some("links") => true,
                Some("lines") => words.any(|word| word.starts_with("links")),
                _ => line.contains(pages::BASE),
            }
        }
        Act::Print { text, .. } => text.contains(pages::BASE),
        _ => false,
    }
}

/// Why the host of `act` cannot do it, if it cannot. Such an act ends the
/// attempt as one that could not be arranged, and `catalog_tests` names it.
pub(super) fn unable(act: &Act) -> Option<Error> {
    let herdr2 = |host: &String| HERDR2.contains(&host.as_str());
    let what = match act {
        // The app itself owns the focus and the panes of a Herdr 2 host.
        Act::FocusPane { host, .. } if herdr2(host) => "pane focus",
        Act::Popup { host, .. } if herdr2(host) => "popup",
        Act::Fault {
            kind: FaultKind::SlowDial(ms) | FaultKind::HoldUpload(ms),
            ..
        } if *ms > SLOWEST => return Some(Error::SlowDial),
        Act::Fault { host, kind } => match kind {
            FaultKind::SlowDial(_) | FaultKind::Silent => return None,
            // A Herdr 1 takes an image and says nothing.
            FaultKind::HoldUpload(_) | FaultKind::LoseUpload if herdr2(host) => return None,
            FaultKind::HoldUpload(_) | FaultKind::LoseUpload => {
                return Some(Error::NoAnswer);
            }
            // It tells its viewers what changed by events, in no order that an
            // answer depends on.
            _ if herdr2(host) => "snapshot",
            _ => return None,
        },
        Act::Arrange { host, names, .. }
            if herdr2(host) && names.keys().any(|id| id.starts_with('p')) =>
        {
            "pane names"
        }
        Act::Agent { state, .. } if State::parse(state).is_none() => {
            return Some(Error::State(state.clone()));
        }
        Act::Open {
            prefix: Some(prefix),
            ..
        } if !is_prefix(prefix) => return Some(Error::Prefix(prefix.clone())),
        Act::Arrange { .. } => return Plan::of(act)?.err(),
        _ => return None,
    };
    Some(Error::Unsupported(what))
}

/// A letter with Control or Option: every other key is either text or one of
/// yebisu's own.
fn is_prefix(prefix: &str) -> bool {
    let letter = (prefix.strip_prefix("ctrl-")).or_else(|| prefix.strip_prefix("alt-"));
    letter.is_some_and(|key| key.len() == 1 && key.bytes().all(|c| c.is_ascii_lowercase()))
}

/// Connects the production Herdr 1 client to a running practice host. Waits
/// for the host: never call it on the UI thread.
#[cfg(test)]
pub(crate) fn dial_herdr1(name: &str) -> crate::Result<sheprd_client::Client> {
    client(Practice::connect(name, HERDR1)?)
}

/// The same for the app, whose dial goes on while the host holds it back.
pub(crate) async fn reach_herdr1(
    name: &str,
    executor: &gpui::BackgroundExecutor,
) -> crate::Result<sheprd_client::Client> {
    let dialed = Practice::running()?.dial(name, HERDR1)?;
    client(dialed.ready(executor).await)
}

fn client(stream: std::os::unix::net::UnixStream) -> crate::Result<sheprd_client::Client> {
    sheprd_client::connect_with_connector(
        sheprd_client::ConnectTarget::Local,
        sheprd_client::ConnectOptions::default(),
        true,
        move |_, _| Ok(stream),
    )
    .map_err(|error| crate::Error::Ssh(error.to_string()))
}

/// Connects the production Herdr 2 client, with the app's history policy.
/// Waits for the host: never call it on the UI thread.
pub(crate) fn dial_herdr2(
    name: &str,
    session: &str,
) -> crate::Result<sheprd_core_client::CoreBackend> {
    // A real host starts another core for another name; the session needs one.
    if session != "default" {
        return Err(Error::Session(session.to_owned()).into());
    }
    let stream = Practice::connect(name, HERDR2)?;
    let timeouts = stream
        .set_read_timeout(Some(Duration::from_millis(10)))
        .and_then(|()| stream.set_write_timeout(Some(Duration::from_secs(5))));
    timeouts.map_err(Error::from)?;
    let core = sheprd_core_client::Core::over(stream)?;
    Ok(crate::core::history::backend(core))
}

/// How an act that switches something on or off is recorded.
fn switched(name: &str, on: bool) -> String {
    if on {
        name.to_owned()
    } else {
        format!("{name} off")
    }
}

#[cfg(test)]
#[path = "practice/app_tests.rs"]
mod app_tests;
#[cfg(test)]
#[path = "practice/block_tests.rs"]
mod block_tests;
#[cfg(test)]
#[path = "practice/practice_tests.rs"]
pub(super) mod tests;

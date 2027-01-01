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
//! `popup off`, `delay 800`, `refuse`, `drop`, `restore`, `restart`,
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
    sync::{
        Arc, Mutex, OnceLock, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use yebisu_check::catalog::{Act, FaultKind};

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
mod shell;
use arrange::{Plan, State};
use host::Host;
use pages::Pages;

/// The reserved domain; `.invalid` never resolves (RFC 2606).
const DOMAIN: &str = "@practice.invalid";
const HERDR1: [&str; 2] = ["h1", "h1b"];
const HERDR2: [&str; 2] = ["h2", "h2b"];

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
    HERDR1.into_iter().chain(HERDR2).map(address)
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("a practice host starts with {0}")]
    Arrangement(&'static str),
    #[error("the practice host {0} is busy")]
    Busy(String),
    #[error("a practice connection failed: {0}")]
    Io(#[from] io::Error),
    #[error("no practice host runs outside a device session")]
    NotRunning,
    #[error("the practice pages cannot be served: {0}")]
    Pages(#[source] io::Error),
    #[error("{0} is no Herdr prefix")]
    Prefix(String),
    #[error("Herdr 2 has no space {0} on a practice host")]
    Session(String),
    #[error("a practice host holds a dial back for a minute at most")]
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

/// A host's Herdr config: the app reads the file, the daemon its keys.
#[derive(Clone, Default)]
struct Config(Arc<Mutex<Option<String>>>);

impl Config {
    fn prefix(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
    /// As an act names it (`ctrl-a`).
    fn set_prefix(&self, prefix: Option<&str>) {
        let prefix = prefix.map(|prefix| prefix.replace('-', "+"));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = prefix;
    }
    /// The file's text, and the `[keys]` that Herdr 1 tells its viewers. `None`
    /// is a host without a config file, which has Herdr's defaults.
    fn profile(&self) -> Option<String> {
        self.prefix()
            .map(|prefix| format!("[keys]\nprefix = \"{prefix}\"\n"))
    }
}

/// A host, with what the session reads of it without asking its thread.
struct Known {
    host: Host,
    config: Config,
    /// A Herdr 2 core that the next gesture's start replaces.
    changed: Arc<AtomicBool>,
    /// The last `open` replaced it.
    replaced: AtomicBool,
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
        for name in HERDR1.into_iter().chain(HERDR2) {
            let (config, changed) = (Config::default(), Arc::default());
            let host = if HERDR1.contains(&name) {
                Host::start(name, herdr1::Herdr1::new(name, config.clone()))
            } else {
                Host::start(name, herdr2::Herdr2::new(name, Arc::clone(&changed)))
            };
            match host {
                Ok(host) => {
                    let known = Known {
                        host,
                        config,
                        changed,
                        replaced: AtomicBool::new(false),
                    };
                    hosts.insert(name, known);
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
        let (Act::Open { host, .. }
        | Act::Shell { host, .. }
        | Act::Indent { host, .. }
        | Act::Print { host, .. }
        | Act::FocusPane { host, .. }
        | Act::Popup { host, .. }
        | Act::Delay { host, .. }
        | Act::Refuse { host }
        | Act::Drop { host }
        | Act::Restore { host }
        | Act::Restart { host }
        | Act::Incompatible { host, .. }
        | Act::ReportKeys { host, .. }
        | Act::Arrange { host, .. }
        | Act::Fault { host, .. }
        | Act::Agent { host, .. }) = act
        else {
            return Ok(false);
        };
        if let Some(error) = unable(act) {
            return Err(error.into());
        }
        let known = self.0.hosts.get(host.as_str());
        let known = known.ok_or_else(|| Error::Unknown(host.clone()))?;
        if let Act::Open { prefix, .. } = act {
            known.config.set_prefix(prefix.as_deref());
            // Before the host's thread does it, which clears the mark.
            let changed = known.changed.load(Ordering::Acquire);
            known.replaced.store(changed, Ordering::Release);
        }
        if prints_a_page(act) {
            self.serve_pages().map_err(Error::Pages)?;
        }
        if !known.host.act(act.clone()) {
            return Err(Error::Busy(host.clone()).into());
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

    /// The app's end of a connection to `name`, if it is one of `kind`.
    fn dial(&self, name: &str, kind: [&str; 2]) -> Result<std::os::unix::net::UnixStream, Error> {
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
    Ok(host.config.profile())
}

/// Whether the `open` just asked for starts the Herdr 2 core `name` again,
/// because its terminals or its document were not those of the start any more.
/// Its connections end with it.
pub(crate) fn starts_again(name: &str) -> bool {
    let practice = Practice::running().ok();
    practice.is_some_and(|practice| {
        let host = practice.0.hosts.get(name);
        host.is_some_and(|host| host.replaced.load(Ordering::Acquire))
    })
}

/// The text of a named block, as `block NAME` prints it.
#[cfg(test)]
pub(super) fn block(name: &str) -> Option<String> {
    shell::print::block(name)
}

/// Whether `act` prints an address of [`pages`].
fn prints_a_page(act: &Act) -> bool {
    match act {
        Act::Shell { line, .. } => {
            let mut words = line.split_whitespace();
            match words.next() {
                Some("links") => true,
                Some("lines") => words.any(|word| word == "links"),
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
            kind: FaultKind::SlowDial(ms),
            ..
        } if *ms > SLOWEST => return Some(Error::SlowDial),
        // It tells its viewers what changed by events, in no order that an
        // answer depends on.
        Act::Fault { host, kind } if herdr2(host) && !matches!(kind, FaultKind::SlowDial(_)) => {
            "snapshot"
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
pub(crate) fn dial_herdr1(name: &str) -> crate::Result<sheprd_client::Client> {
    let stream = Practice::running()?.dial(name, HERDR1)?;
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
    let stream = Practice::running()?.dial(name, HERDR2)?;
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

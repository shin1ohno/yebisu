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
//! that replaces another `popup2`.
//!
//! Commands (`Event::Request`) by their wire names: on Herdr 1 `pane.split`,
//! `tab.focus` and the like with the pane, tab or workspace as the target; on
//! Herdr 2 `terminal.run`, `terminal.kill`, `terminal.attach` and `doc.set`.
//! What has no method on the wire is `attach` and `detach` (the connection),
//! `resize`, `focus` and `blur` on Herdr 1, `terminal.detach`,
//! `terminal.resize`, `terminal.focus` and `terminal.blur` on Herdr 2. A
//! wheel turn that scrolls Herdr 1's own view is `pane.wheel`: no program got
//! it. Lists and document reads, which the app repeats by itself, are left out.
//!
//! Acts (`Event::Host`) as they take effect: `focus_pane p2`, `popup`,
//! `popup off`, `delay 800`, `refuse` and later `refused pane.split`, `drop`,
//! `restore`, `restart`, `incompatible`, `incompatible off`, `report_keys`,
//! `report_keys off`, `shell cat`, `print`, `indent 24`, and `open` at a
//! gesture's start. One that could not be done, also
//! for want of a program in front, is `failed focus_pane p9`.
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};
use yebisu_check::catalog::Act;

mod chord;
mod decode;
mod herdr1;
mod herdr2;
mod host;
mod line;
mod orders;
mod pane;
mod screen;
mod shell;
use host::Host;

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

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the practice host {0} is busy")]
    Busy(String),
    #[error("a practice connection failed: {0}")]
    Io(#[from] io::Error),
    #[error("no practice host runs outside a device session")]
    NotRunning,
    #[error("Herdr 2 has no space {0} on a practice host")]
    Session(String),
    #[error("Herdr 2 has no {0} on its hosts")]
    Unsupported(&'static str),
    #[error("the practice host {0} is not reachable")]
    Unreachable(String),
    #[error("there is no practice host {0} for this Herdr")]
    Unknown(String),
}

/// The running hosts. The last clone to go ends them and their connections.
#[derive(Clone)]
pub(crate) struct Practice(Arc<BTreeMap<&'static str, Host>>);

/// The hosts the dial hooks reach. Weak, so they end with their session.
static RUNNING: Mutex<Weak<BTreeMap<&'static str, Host>>> = Mutex::new(Weak::new());

impl Practice {
    /// Starts the hosts and lets the app dial them. A host whose thread could
    /// not start is missing: dialing it fails.
    pub(crate) fn start() -> Self {
        let mut hosts = BTreeMap::new();
        for name in HERDR1 {
            hosts.insert(name, Host::start(name, herdr1::Herdr1::new(name)));
        }
        for name in HERDR2 {
            hosts.insert(name, Host::start(name, herdr2::Herdr2::new(name)));
        }
        let hosts = hosts
            .into_iter()
            .filter_map(|(name, host)| {
                host.inspect_err(|error| tracing::warn!(%error, name, "practice host"))
                    .ok()
                    .map(|host| (name, host))
            })
            .collect();
        let practice = Self(Arc::new(hosts));
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(&practice.0);
        practice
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
        let known = self.0.get(host.as_str());
        let known = known.ok_or_else(|| Error::Unknown(host.clone()))?;
        if !known.act(act.clone()) {
            return Err(Error::Busy(host.clone()).into());
        }
        // The host is at a gesture's start; showing it is the app's.
        Ok(!matches!(act, Act::Open { .. }))
    }

    /// The app's end of a connection to `name`, if it is one of `kind`.
    fn dial(&self, name: &str, kind: [&str; 2]) -> Result<std::os::unix::net::UnixStream, Error> {
        let host = self.0.get(name).filter(|_| kind.contains(&name));
        let host = host.ok_or_else(|| Error::Unknown(name.to_owned()))?;
        host.dial()?
            .ok_or_else(|| Error::Unreachable(name.to_owned()))
    }
}

/// Why the host of `act` cannot do it, if it cannot. Such an act ends the
/// attempt as one that could not be arranged, and `catalog_tests` names it.
pub(super) fn unable(act: &Act) -> Option<Error> {
    let what = match act {
        // The app itself owns the focus and the panes of a Herdr 2 host.
        Act::FocusPane { host, .. } if HERDR2.contains(&host.as_str()) => "pane focus",
        Act::Popup { host, .. } if HERDR2.contains(&host.as_str()) => "popup",
        // In the catalog's vocabulary, but not built yet.
        Act::Arrange { .. } => "arrange",
        Act::Fault { .. } => "fault",
        Act::Agent { .. } => "agent",
        Act::Open {
            prefix: Some(_), ..
        } => "a prefix of its own",
        _ => return None,
    };
    Some(Error::Unsupported(what))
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
#[path = "practice/practice_tests.rs"]
mod tests;

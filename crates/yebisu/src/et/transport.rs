//! The ET side of a Herdr 2 dial (E2a): decide with `select::choose`, start
//! ET when it allows, and dial SSH otherwise or when ET does not start. The
//! caller (`core/transport.rs` on the device) gathers the facts and owns the
//! SSH dial; host tests drive this with a fake client (`test_support.rs`).
use super::{
    destination::{self, Destination, HostEt, Limit},
    pinning,
    registry::{self, CurrentRevisions, Epoch, Guard, Revisions, Revoked},
    seam::{Bootstrap, DISCONNECT_TIMEOUT, Duplex, Link, Plan, Start, Started},
    select::{self, Choice, Facts, Why},
};
use crate::hosts::mutants::{Mutant, mutated};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, SocketAddrV4},
    sync::{Arc, Weak},
};

/// What the dial knows about its host.
pub(crate) struct Host<'a> {
    /// The saved target, `user@host[:port]`.
    pub(crate) target: &'a str,
    /// Its ET setting, destination (if any) and limit; `None` dials SSH.
    pub(crate) et: Option<HostEt>,
    /// Its epoch, taken before `et` was read (`registry::epoch`): a change
    /// of the setting or the host's removal after that ends the session
    /// this dial starts, at its registration.
    pub(crate) epoch: Epoch,
    pub(crate) jumps: bool,
    pub(crate) history_qa: bool,
}

/// What the dial may use.
pub(crate) struct Env<'a> {
    pub(crate) client: Option<&'a dyn Start>,
    pub(crate) resolve: &'a dyn Fn(&Destination) -> io::Result<Vec<SocketAddr>>,
    /// The owner's revisions now; `None` when it cannot tell.
    pub(crate) revisions: Option<Revisions>,
    /// Reads them again later, for revocation.
    pub(crate) current: CurrentRevisions,
}

/// The stream a dial produced.
pub(crate) enum Dialed<S> {
    Et(Carrying),
    Ssh(S),
}

/// An ET stream that keeps its session's control while the core holds it,
/// and ends the session when the core lets it go: a detach, a switch, a
/// loss or the view's end (KILL_SESSION, never waiting). A parked link's
/// core is held, so a Background ends nothing.
///
/// A session that will not reconnect (its watch refused: the host was
/// pinned to SSH or the session revoked) ends the stream: reads see the
/// end, so the core ends and its redial runs, writes fail, and the host's
/// next dial is SSH. So does a session that ended on its own error (T5).
pub(crate) struct Carrying {
    stream: Box<dyn Duplex>,
    link: Arc<dyn Link>,
    /// The link it was registered under (`registry::register`).
    generation: Option<u64>,
    /// The saved target, marked lost when the session cannot go on.
    target: String,
}

impl Carrying {
    /// The session's control, for what the core is handed besides this
    /// stream (`Link::nudge`, `Link::lively`). Weak, as in the registry: the
    /// stream owns the session, and its control ends with it.
    #[allow(dead_code, reason = "core/ calls it once its own waits are gone")]
    pub(crate) fn link(&self) -> Weak<dyn Link> {
        Arc::downgrade(&self.link)
    }

    /// Whether the session can no longer carry the core; marks the host
    /// lost when it cannot.
    fn gone(&self) -> bool {
        let refused = self.link.refused() && !mutated(Mutant::EtRefusalKept);
        let gone = refused || self.link.failed();
        if gone && !mutated(Mutant::EtFailureNotLost) {
            registry::mark_lost(&self.target);
        }
        gone
    }
}

impl Read for Carrying {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.link.refused() && self.gone() {
            crate::diagnostics::record("et_refused_end");
            return Ok(0);
        }
        let read = self.stream.read(bytes);
        if matches!(read, Ok(0)) || read.as_ref().is_err_and(|error| !waiting(error)) {
            self.gone();
        }
        read
    }
}

impl Write for Carrying {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.link.refused() && self.gone() {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the ET session will not reconnect",
            ));
        }
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl Drop for Carrying {
    fn drop(&mut self) {
        if mutated(Mutant::EtKeepsOnDrop) {
            return;
        }
        if let Some(generation) = self.generation {
            registry::forget(generation);
        }
        self.gone();
        let closed: Box<dyn Duplex> = Box::new(io::Cursor::new(Vec::new()));
        self.link.end(std::mem::replace(&mut self.stream, closed));
    }
}

/// A read that found no data yet; the session goes on.
fn waiting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

/// The transport `host` takes. Gathers the lost mark only for a host with an
/// ET setting, so the default dial changes no ET state.
pub(crate) fn choice(host: &Host<'_>, env: &Env<'_>) -> Choice {
    let default = mutated(Mutant::EtByDefault)
        .then(|| destination::host_address(host.target))
        .flatten()
        .map(|own| HostEt::at(own, Limit::default()));
    let Some(et) = host.et.as_ref().or(default.as_ref()) else {
        return Choice::Ssh(Why::NotChosen);
    };
    let facts = Facts {
        target: host.target,
        et: Some(et),
        client: env.client.is_some(),
        jumps: host.jumps,
        history_qa: host.history_qa,
        pinned: pinning::pinned(host.target),
        after_loss: registry::take_lost(host.target),
        revisions: env.revisions.is_some(),
    };
    select::choose(&facts, env.resolve)
}

/// Dials `host`'s Herdr 2 `command`: over ET when [`choice`] allows it and
/// the start succeeds, else through `ssh`. `bootstrap` opens the start's
/// SSH channel on the pinned host.
pub(crate) fn dial<S>(
    host: &Host<'_>,
    command: &str,
    env: Env<'_>,
    bootstrap: Bootstrap,
    ssh: impl FnOnce() -> crate::Result<S>,
) -> crate::Result<Dialed<S>> {
    match (choice(host, &env), env.client, env.revisions) {
        (Choice::Et(address), Some(client), Some(revisions)) => {
            let guard = Arc::new(Guard::new(host.target, revisions, env.current));
            let plan = Plan {
                address,
                command: command.to_owned(),
                disconnect_timeout: DISCONNECT_TIMEOUT,
                bootstrap,
                watch: guard.clone(),
            };
            match client.start(plan) {
                Ok(Started { stream, link }) => {
                    match registry::register(&link, guard, host.epoch) {
                        Ok(generation) => {
                            return Ok(Dialed::Et(carrying(
                                host, address, stream, link, generation,
                            )));
                        }
                        // A change of the host's setting, its removal or other
                        // revisions came while it dialed (review N2): the
                        // session ends unregistered, and this dial takes SSH.
                        Err(Revoked) => {
                            link.end(stream);
                            crate::diagnostics::record("et_ssh_revoked");
                        }
                    }
                }
                Err(error) => {
                    crate::diagnostics::record("et_ssh_start_failed");
                    tracing::warn!(%error, "ET did not start; dialing SSH");
                }
            }
        }
        (Choice::Ssh(why), _, _) => {
            if let Some(code) = why.code() {
                crate::diagnostics::record(code);
            }
        }
        // `choice` allows ET only with a client and revisions.
        (Choice::Et(_), _, _) => crate::diagnostics::record("et_ssh_unavailable"),
    }
    ssh().map(Dialed::Ssh)
}

/// The stream of a session [`dial`] started at `address` and registered
/// under `generation`.
fn carrying(
    host: &Host<'_>,
    address: SocketAddrV4,
    stream: Box<dyn Duplex>,
    link: Arc<dyn Link>,
    generation: Option<u64>,
) -> Carrying {
    crate::diagnostics::record("et_dialed");
    // Only a host set to no limit gets here (`pick`).
    if !destination::in_tailnet(*address.ip()) {
        crate::diagnostics::record("et_dialed_outside_tailnet");
    }
    // A host without a destination of its own, which only no limit allows,
    // dialed the address SSH connects to.
    if host
        .et
        .as_ref()
        .is_some_and(|et| et.destination().is_none())
    {
        crate::diagnostics::record("et_dialed_host_address");
    }
    Carrying {
        stream,
        link,
        generation,
        target: host.target.to_owned(),
    }
}

/// The core over what [`dial`] produced. A core that does not start over
/// its ET stream (etserver out of reach after the start, or the session
/// refused) falls back to SSH within the same dial; the ET stream is
/// dropped first, which ends its session.
pub(crate) fn core_over<S, C>(
    dialed: Dialed<S>,
    over_et: impl FnOnce(Carrying) -> crate::Result<C>,
    over_ssh: impl FnOnce(S) -> crate::Result<C>,
    ssh: impl FnOnce() -> crate::Result<S>,
) -> crate::Result<C> {
    match dialed {
        Dialed::Ssh(stream) => over_ssh(stream),
        Dialed::Et(stream) => match over_et(stream) {
            Ok(core) => Ok(core),
            Err(error) => {
                crate::diagnostics::record("et_ssh_core_failed");
                tracing::warn!(%error, "Herdr 2 did not start over ET; dialing SSH");
                over_ssh(ssh()?)
            }
        },
    }
}

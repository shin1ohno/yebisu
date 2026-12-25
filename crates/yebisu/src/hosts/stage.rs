//! Where a connection to a host stopped. The SSH client has one answer,
//! "unreachable", for a name it could not look up, a port that refused, a
//! port that did not answer and a key exchange that never ended
//! (`ssh_failure` in sheprd-client `ssh/ipad.rs`). So after that answer the
//! same steps are taken once more without SSH: look the name up, open the
//! port. Nothing is sent and no key is read; the outcome only chooses a text.
use herdr_ssh::Target;
use std::{
    io,
    net::{SocketAddr, TcpStream, ToSocketAddrs as _},
    sync::mpsc,
    time::Duration,
};

/// The step a connection did not get past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Lookup,
    /// The host answered: nothing listens on the port.
    Refused,
    /// No answer from the port.
    Connect,
    /// The port opened, so the SSH negotiation is what did not end.
    Negotiation,
}

impl Stage {
    /// What did not work, in words `reach` knows as "no answer".
    pub(crate) fn text(self, port: u16) -> String {
        match self {
            Self::Lookup => "the host is unreachable: its name was not found".into(),
            Self::Refused => {
                format!("the host is unreachable: nothing accepts connections on port {port}")
            }
            Self::Connect => format!("the host is unreachable: port {port} did not answer"),
            Self::Negotiation => format!(
                "the host did not answer in time: port {port} is open, but the SSH negotiation did not finish"
            ),
        }
    }

    /// The code in the diagnostics log, which names no host.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Lookup => "host_lookup_failed",
            Self::Refused => "host_port_refused",
            Self::Connect => "host_port_silent",
            Self::Negotiation => "host_negotiation_failed",
        }
    }
}

/// The two steps before SSH: the system's, or a test's.
pub(crate) trait Network {
    fn lookup(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>>;
    fn connect(&self, address: SocketAddr) -> io::Result<()>;
}

/// The most addresses of one name that are tried.
const ADDRESSES: usize = 4;

/// Where a connection to `target` stops now; `None` when `target` cannot be
/// read. Blocks: call it off the UI thread.
pub(crate) fn find(target: &str, network: &impl Network) -> Option<Stage> {
    let target = Target::parse(target).ok()?;
    let addresses = network
        .lookup(&target.host, target.port)
        .unwrap_or_default();
    if addresses.is_empty() {
        return Some(Stage::Lookup);
    }
    let mut stage = Stage::Connect;
    for address in addresses.into_iter().take(ADDRESSES) {
        match network.connect(address) {
            Ok(()) => return Some(Stage::Negotiation),
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                stage = Stage::Refused;
            }
            Err(_) => {}
        }
    }
    Some(stage)
}

/// This iPad's own network. Each step is bounded: the system's lookup cannot
/// be cancelled, so it runs on its own thread and a slow one is left behind.
pub(crate) struct System;

const LOOKUP: Duration = Duration::from_secs(2);
const CONNECT: Duration = Duration::from_secs(1);

impl Network for System {
    fn lookup(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        let (answer, answered) = mpsc::sync_channel(1);
        let host = host.to_owned();
        std::thread::Builder::new()
            .name("yebisu-host-lookup".into())
            .spawn(move || {
                let found = (host.as_str(), port).to_socket_addrs();
                let _ = answer.send(found.map(|found| found.take(ADDRESSES).collect()));
            })?;
        answered
            .recv_timeout(LOOKUP)
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
    }

    fn connect(&self, address: SocketAddr) -> io::Result<()> {
        TcpStream::connect_timeout(&address, CONNECT).map(drop)
    }
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;

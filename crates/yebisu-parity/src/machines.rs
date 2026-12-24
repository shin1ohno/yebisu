//! Machines a person may want to add, found in places that already name them.
//!
//! An SSH config, `tailscale status --json`, the machines a connected Herdr
//! knows and Bonjour each give [`Candidate`]s. [`suggest`] makes one list of
//! them without the saved machines, and [`fill`] gives the Add host form what
//! a tap on a row writes. Callers do the IO: nothing here reads a file, asks
//! a host or resolves a name, and a suggestion is never trusted. The person
//! still compares the host key.
//!
//! All text here comes from other computers. Names lose their invisible
//! characters, hosts and accounts must pass the grammar of [`SshTarget`], and
//! every source has a limit on its size and its rows.

mod fill;
mod known;
mod name;
mod ssh_config;
mod suggest;
mod tailnet;
mod target;

pub use fill::{Filled, fill, fill_through};
pub use known::known_to_herdr;
pub use ssh_config::{
    ConfigReport, MAX_ALIASES, MAX_CONFIG_BYTES, read_pasted_config, read_ssh_config,
};
pub use suggest::{MAX_SUGGESTIONS, Suggestion, Suggestions, suggest};
pub use tailnet::{MAX_TAILNET_BYTES, TailnetReport, read_tailscale_status};
pub use target::{Address, SshTarget};

/// The most jumps one route may have (`herdr_ssh::MAX_JUMPS`).
pub const MAX_JUMPS: usize = 3;

/// Who named a machine, best first. A config entry says the most about how to
/// connect, a target in Herdr's list has worked before, and a tailnet name
/// answers on more networks than a Bonjour one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// A `Host` entry of an SSH config.
    SshConfig,
    /// The machine list of a connected Herdr.
    Herdr,
    /// An online peer of a tailnet.
    Tailscale,
    /// An SSH service announced on this network.
    Bonjour,
}

impl Source {
    /// The source's name as a row shows it.
    pub fn text(self) -> &'static str {
        match self {
            Self::SshConfig => "SSH config",
            Self::Herdr => "Herdr",
            Self::Tailscale => "Tailscale",
            Self::Bonjour => "Bonjour",
        }
    }
}

/// Why an entry of an SSH config cannot become a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// It is a Git hosting service, not a machine.
    CodeHost,
    /// Its host name is outside the grammar of [`SshTarget`].
    HostName,
    /// One of its jumps cannot be read.
    Jump,
    /// It connects by running a command.
    ProxyCommand,
    /// It names the computer the config is on, seen from itself.
    ThisComputer,
    /// Its route has more than [`MAX_JUMPS`] jumps, or one machine twice.
    TooManyJumps,
    /// Its account name is outside the grammar of [`SshTarget`].
    User,
}

impl Blocked {
    /// The reason, for the line that lists what was left out.
    pub fn text(self) -> &'static str {
        match self {
            Self::CodeHost => "a code hosting service",
            Self::HostName => "its host name has characters that yebisu cannot use",
            Self::Jump => "one of its jumps cannot be read",
            Self::ProxyCommand => "it runs a command to connect",
            Self::ThisComputer => "it is only reachable on the computer that has this file",
            Self::TooManyJumps => "it goes through more than 3 jumps, or through one machine twice",
            Self::User => "its user name has characters that yebisu cannot use",
        }
    }
}

/// An entry that was found but cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// Its name, cleaned for display.
    pub name: String,
    /// The reason.
    pub why: Blocked,
}

/// One machine as one source reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Who reported it.
    pub source: Source,
    /// Its name, cleaned for display and never empty.
    pub name: String,
    /// The name `ssh` knows it by on the computer that listed it.
    pub alias: Option<String>,
    /// Where it answers.
    pub address: Address,
    /// The machine's other host names and addresses, on the same port.
    pub also: Vec<String>,
    /// The route to it, first contacted first.
    pub jumps: Vec<Address>,
    /// The name its key is pinned under, when that is not its own.
    pub key_alias: Option<String>,
    /// The saved computer whose files or programs named it.
    pub seen_on: Option<SshTarget>,
}

impl Candidate {
    /// A machine reached directly, such as a Bonjour service.
    pub fn new(source: Source, name: &str, address: Address) -> Self {
        Self {
            source,
            name: name::display(name, address.host()),
            alias: None,
            address,
            also: Vec::new(),
            jumps: Vec::new(),
            key_alias: None,
            seen_on: None,
        }
    }
}

/// The route to `address`, checked. A loopback address only means something
/// on the computer that listed it, so the route starts there.
fn route(
    address: &Address,
    mut jumps: Vec<Address>,
    seen_on: Option<&SshTarget>,
) -> Result<Vec<Address>, Blocked> {
    let first = jumps.first().unwrap_or(address);
    if target::is_loopback(first.host()) {
        // Its own SSH port leads back to the computer itself.
        let computer = seen_on
            .filter(|computer| computer.port() != first.port())
            .ok_or(Blocked::ThisComputer)?;
        jumps.insert(0, Address::from(computer));
    }
    // `herdr_ssh::Route` takes each host and port once.
    let again = |(at, jump): (usize, &Address)| {
        jump.same_place(address) || jumps[..at].iter().any(|other| other.same_place(jump))
    };
    if jumps.len() > MAX_JUMPS || jumps.iter().enumerate().any(again) {
        return Err(Blocked::TooManyJumps);
    }
    Ok(jumps)
}

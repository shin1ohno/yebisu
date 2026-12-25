//! Machines from an OpenSSH client configuration.
//!
//! Nothing resolves an alias for yebisu, so this does what `ssh` would do for
//! the keywords that say where a machine is: `HostName`, `User`, `Port`,
//! `ProxyJump` and `HostKeyAlias`. The first value of a keyword wins, over
//! every `Host` block that matches. What it cannot know, it reports instead
//! of guessing: `Match` conditions, commands, and files it was not given. Key
//! files are not read, because the iPad signs with its own key.
mod rules;
mod syntax;

use super::target::{DEFAULT_PORT, checked_user};
use super::{Address, Blocked, Candidate, MAX_JUMPS, Refused, Source, SshTarget, name, route};
use crate::{Error, Result};
use rules::{Hop, Proxy, Rules};
use syntax::Steps;

/// The longest config read, in bytes, with every file it includes.
pub const MAX_CONFIG_BYTES: usize = 256 * 1024;
/// The most `Host` names taken from one config.
pub const MAX_ALIASES: usize = 256;

/// Hosting services for code. They accept SSH but have no shell.
const CODE_HOSTS: [&str; 11] = [
    // keep-sorted start
    "bitbucket.org",
    "codeberg.org",
    "gitea.com",
    "gitee.com",
    "github.com",
    "gitlab.com",
    "heroku.com",
    "hf.co",
    "sr.ht",
    "ssh.dev.azure.com",
    "vs-ssh.visualstudio.com",
    // keep-sorted end
];

/// What one SSH config holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigReport {
    /// The machines that can be used, in file order.
    pub candidates: Vec<Candidate>,
    /// The named entries that cannot, each with its reason.
    pub refused: Vec<Refused>,
    /// `Include` arguments whose files were not read, or not all of them.
    pub unread_includes: Vec<String>,
    /// `Match` blocks that were not evaluated.
    pub skipped_matches: usize,
    /// Lines with a known keyword and no readable value.
    pub skipped_lines: usize,
    /// Names over [`MAX_ALIASES`].
    pub left_out: usize,
}

/// Reads a config a person pasted. No file it includes is at hand, and it
/// does not say whose account to use when it has no `User`.
pub fn read_pasted_config(text: &str) -> Result<ConfigReport> {
    read_ssh_config(text, None, &mut |_| None)
}

/// Reads the config of the saved computer `seen_on`. `include` gives the
/// texts of the files that one `Include` argument names, or `None` when they
/// cannot be read. Without `User`, `ssh` there signs in with the account that
/// runs it, which is the account of `seen_on`.
pub fn read_ssh_config(
    text: &str,
    seen_on: Option<&SshTarget>,
    include: &mut dyn FnMut(&str) -> Option<Vec<String>>,
) -> Result<ConfigReport> {
    if text.len() > MAX_CONFIG_BYTES {
        return Err(Error::TooLarge {
            what: "the SSH config",
            limit: MAX_CONFIG_BYTES,
        });
    }
    let mut steps = Steps::new();
    let mut rules = Rules::read(text, include, &mut steps)?;
    let mut report = ConfigReport {
        unread_includes: std::mem::take(&mut rules.unread_includes),
        skipped_matches: rules.skipped_matches,
        skipped_lines: rules.skipped_lines,
        left_out: rules.left_out,
        ..ConfigReport::default()
    };
    let mut resolver = Resolver {
        rules: &rules,
        seen_on,
        steps,
    };
    for alias in &rules.aliases {
        match resolver.machine(alias) {
            Ok(candidate) => report.candidates.push(candidate),
            Err(Stop::Blocked(why)) => report.refused.push(Refused {
                name: name::display(alias, "?"),
                why,
            }),
            Err(Stop::Failed(error)) => return Err(error),
        }
    }
    Ok(report)
}

/// Why resolving one name ended early.
enum Stop {
    /// This entry cannot be used; the next one may be.
    Blocked(Blocked),
    /// The whole config is refused.
    Failed(Error),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

impl From<Blocked> for Stop {
    fn from(why: Blocked) -> Self {
        Self::Blocked(why)
    }
}

/// Where one name leads.
struct Place<'a> {
    address: Address,
    proxy: Option<&'a Proxy>,
    key_alias: Option<&'a str>,
}

struct Resolver<'a> {
    rules: &'a Rules,
    seen_on: Option<&'a SshTarget>,
    steps: Steps,
}

impl<'a> Resolver<'a> {
    /// The row for `alias`.
    fn machine(&mut self, alias: &str) -> Result<Candidate, Stop> {
        let place = self.place(&Hop {
            user: None,
            name: alias.to_owned(),
            port: None,
        })?;
        let jumps = self.jumps(&place)?;
        let jumps = route(&place.address, jumps, self.seen_on)?;
        let key_alias = place
            .key_alias
            .filter(|name| *name != place.address.pin_name())
            .map(str::to_owned);
        Ok(Candidate {
            alias: Some(alias.to_owned()),
            jumps,
            key_alias,
            seen_on: self.seen_on.cloned(),
            ..Candidate::new(Source::SshConfig, alias, place.address)
        })
    }

    /// The address of a name, with what a jump wrote before the config.
    fn place(&mut self, hop: &Hop) -> Result<Place<'a>, Stop> {
        let rules = self.rules;
        let entry = rules.entry(&hop.name, &mut self.steps)?;
        let user = match (&hop.user, entry.user) {
            (Some(user), _) => Some(user.as_str()),
            (None, Some(user)) => user,
            (None, None) => self.seen_on.map(SshTarget::user),
        };
        let host = match entry.host_name {
            Some(text) => expand(text, &hop.name).ok_or(Blocked::HostName)?,
            None => hop.name.clone(),
        };
        if user == Some("git") || is_code_host(&host) || is_code_host(&hop.name) {
            return Err(Blocked::CodeHost.into());
        }
        let port = hop.port.or(entry.port).unwrap_or(DEFAULT_PORT);
        let address = Address::from_parts(None, &host, port).map_err(|_| Blocked::HostName)?;
        let address = match user {
            Some(user) => {
                let user = checked_user(user).map_err(|_| Blocked::User)?;
                address.with_user(&user).map_err(|_| Blocked::User)?
            }
            None => address,
        };
        Ok(Place {
            address,
            proxy: entry.proxy,
            key_alias: entry.key_alias.flatten(),
        })
    }

    /// The jumps to `place`. `ssh` reaches the first jump with that jump's
    /// own configuration, so its jumps come before it.
    fn jumps(&mut self, place: &Place<'a>) -> Result<Vec<Address>, Stop> {
        let mut found: Vec<Address> = Vec::new();
        let mut owner = place.address.clone();
        let mut proxy = place.proxy;
        loop {
            let hops = match proxy {
                None | Some(Proxy::NoJump | Proxy::NoCommand) => return Ok(found),
                Some(Proxy::Command) => return Err(Blocked::ProxyCommand.into()),
                Some(Proxy::Unreadable) => return Err(Blocked::Jump.into()),
                Some(Proxy::TooMany) => return Err(Blocked::TooManyJumps.into()),
                Some(Proxy::Jumps(hops)) => hops,
            };
            let mut legs = Vec::new();
            let mut next = None;
            for hop in hops {
                let leg = self.place(hop)?;
                // `Host *` with one route for everything names its jumps
                // too. The way to a jump ends at the jump before it, and the
                // first jump can only be reached directly.
                if leg.address.same_place(&owner) {
                    break;
                }
                if legs.is_empty() {
                    next = leg.proxy;
                }
                legs.push(leg.address);
            }
            let Some(first) = legs.first().cloned() else {
                return Ok(found);
            };
            legs.append(&mut found);
            found = legs;
            if found.len() > MAX_JUMPS {
                return Err(Blocked::TooManyJumps.into());
            }
            owner = first;
            proxy = next;
        }
    }
}

/// `HostName` with its two tokens, or `None` for any other.
fn expand(text: &str, alias: &str) -> Option<String> {
    let mut host = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' => match chars.next()? {
                '%' => host.push('%'),
                'h' => host.push_str(alias),
                _ => return None,
            },
            c => host.push(c),
        }
        // Too long for any host name: `%h` must not multiply a long alias.
        if host.len() > 1024 {
            return None;
        }
    }
    Some(host)
}

/// Whether `host` is a code hosting service or a name below one.
fn is_code_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    CODE_HOSTS.iter().any(|service| {
        host.strip_suffix(service)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

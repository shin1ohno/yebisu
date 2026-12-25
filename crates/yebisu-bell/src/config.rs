//! `config.toml` and this origin's identity key (docs/bell.md, "Operating it").
//! A key the program does not know is an error, so a typing mistake cannot
//! leave a weaker policy in force unnoticed.

use crate::{Result, VERSION, paths, paths::StateDir, random};
use p256::ecdsa::SigningKey;
use serde::Deserialize;
use std::{
    fmt,
    io::{Error as IoError, ErrorKind},
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use yebisu_bell_core::{
    card::MAX_NAME,
    id::HostId,
    policy::Policy,
    report::TRIAL_BUILD,
    session, text,
    trust::{self, PublicKey},
};

const FILE: &str = "config.toml";
const MAX_FILE: usize = 64 * 1024;
const IDENTITY: &str = "identity.key";
const DEFAULT_PORT: u16 = 7444;
/// Longer than a week and nobody remembers what the question was about.
pub(crate) const MAX_LIFETIME_MINUTES: u32 = 7 * 24 * 60;
/// Somebody who is at the terminal answers there. A longer wait would only
/// keep the question from somebody who has left.
const MAX_PRESENT_DELAY_SECONDS: u32 = 10 * 60;
const MAX_PATTERNS: usize = 64;
const MAX_PATTERN: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Holds the push key, the devices and the phone-facing server.
    #[default]
    Hub,
    /// Only finds its own waiting agents and dials the hub.
    Satellite,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub role: Role,
    /// How devices name this host.
    pub name: String,
    /// The phone-facing address; `None` on a satellite.
    pub listen: Option<SocketAddr>,
    pub policy: Policy,
    /// On a satellite: whether its hub may type into the terminals here. The
    /// person at the app proves presence to the hub alone, so whoever has the
    /// hub could then run anything on this host.
    pub typing: bool,
    /// On a satellite: where its hub is, as `https://HOST:PORT`, before what the
    /// hub itself says. For a hub that moved while this host was away.
    pub hub: Vec<String>,
    pub trial: Option<Trial>,
}

/// Set by the test runner only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    /// A stand-in for Apple's server on this machine: `http://127.0.0.1:PORT`.
    pub apns_endpoint: String,
    /// In place of `lifetime_minutes`: nobody wants to test an expiry by the
    /// minute.
    pub lifetime: Option<Duration>,
    /// On a satellite: the only way to its hub, so a test can cut it.
    pub dial: Option<SocketAddr>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
struct File {
    role: Role,
    name: Option<String>,
    listen: Option<SocketAddr>,
    policy: Policy,
    link: Option<FileLink>,
    trial: Option<FileTrial>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileLink {
    #[serde(default)]
    typing: bool,
    #[serde(default)]
    hub: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTrial {
    apns_endpoint: String,
    lifetime_ms: Option<u64>,
    dial: Option<SocketAddr>,
}

impl Config {
    /// How long a question may be answered.
    pub fn lifetime(&self) -> Duration {
        let minutes = u64::from(self.policy.lifetime_minutes);
        self.trial
            .as_ref()
            .and_then(|trial| trial.lifetime)
            .unwrap_or(Duration::from_secs(minutes * 60))
    }

    /// The version of a run under this configuration. The report leaves out
    /// every question of a run that calls itself a trial.
    pub fn version(&self) -> String {
        match self.trial {
            Some(_) => format!("{VERSION}+{TRIAL_BUILD}"),
            None => VERSION.to_owned(),
        }
    }

    /// Reads `config.toml`; without one, every default applies.
    pub fn load(state: &StateDir) -> Result<Self> {
        let bytes = state.read(FILE, MAX_FILE)?.unwrap_or_default();
        let mut config = Self::parse(&bytes).map_err(|reason| {
            let source = IoError::new(ErrorKind::InvalidData, reason);
            paths::failed("use", &state.path().join(FILE))(source)
        })?;
        // The rules guard the keys where they are, not only in the usual place.
        config.policy.state_folder = Some(state.path().to_string_lossy().into_owned());
        Ok(config)
    }

    /// The reason names the key that is wrong.
    fn parse(bytes: &[u8]) -> std::result::Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())?;
        let file: File = toml::from_str(text).map_err(|error| {
            let line = error.span().map_or(1, |span| {
                let before = text.get(..span.start).unwrap_or_default();
                before.matches('\n').count() + 1
            });
            format!("line {line}: {}", error.message())
        })?;
        let listen = match (file.role, file.listen) {
            (Role::Hub, listen) => Some(
                listen.unwrap_or_else(|| SocketAddr::from((Ipv4Addr::UNSPECIFIED, DEFAULT_PORT))),
            ),
            (Role::Satellite, None) => None,
            (Role::Satellite, Some(_)) => {
                return Err("listen: a satellite does not listen; it dials the hub".to_owned());
            }
        };
        if file.role == Role::Hub && file.link.is_some() {
            return Err("link: only a satellite has a hub".to_owned());
        }
        let name = match file.name {
            Some(name) => checked_name(name)?,
            None => host_name(),
        };
        let policy = file.policy;
        if !(1..=MAX_LIFETIME_MINUTES).contains(&policy.lifetime_minutes) {
            return Err(format!(
                "lifetime_minutes: must be from 1 to {MAX_LIFETIME_MINUTES}"
            ));
        }
        if policy.present_delay_seconds > MAX_PRESENT_DELAY_SECONDS {
            return Err(format!(
                "present_delay_seconds: must be from 0 to {MAX_PRESENT_DELAY_SECONDS}"
            ));
        }
        let fits = policy.high_risk.len() <= MAX_PATTERNS
            && policy
                .high_risk
                .iter()
                .all(|pattern| !pattern.trim().is_empty() && pattern.len() <= MAX_PATTERN);
        if !fits {
            return Err(format!(
                "high_risk: at most {MAX_PATTERNS} patterns, each of 1 to {MAX_PATTERN} bytes"
            ));
        }
        Ok(Self {
            role: file.role,
            name,
            listen,
            policy,
            typing: file.link.as_ref().is_some_and(|link| link.typing),
            hub: hub_addresses(file.link.map(|link| link.hub).unwrap_or_default())?,
            trial: file.trial.map(checked_trial).transpose()?,
        })
    }
}

/// `HOST:PORT` as the owner writes it, also with the `https://` that `status`
/// on the hub shows.
fn hub_addresses(written: Vec<String>) -> std::result::Result<Vec<String>, String> {
    if written.len() > crate::addresses::MAX_ADDRESSES {
        return Err("link.hub: too many addresses".to_owned());
    }
    let url = |address: String| {
        let plain = address.strip_prefix("https://").unwrap_or(&address);
        let url = format!("https://{plain}");
        let good = crate::link::target(&url).is_some();
        good.then_some(url)
            .ok_or_else(|| "link.hub: write each address as HOST:PORT".to_owned())
    };
    written.into_iter().map(url).collect()
}

fn checked_name(name: String) -> std::result::Result<String, String> {
    let shown_as_written = !name.is_empty() && text::clean_line(&name) == name;
    if shown_as_written && name.len() <= MAX_NAME {
        Ok(name)
    } else {
        Err(format!(
            "name: must be 1 to {MAX_NAME} bytes of plain text on one line"
        ))
    }
}

/// A trial sends device tokens and sealed cards to its endpoint, so a mistake
/// here must not reach another machine.
fn checked_trial(trial: FileTrial) -> std::result::Result<Trial, String> {
    let loopback = trial
        .apns_endpoint
        .strip_prefix("http://")
        .and_then(|rest| rest.trim_end_matches('/').parse::<SocketAddr>().ok())
        .is_some_and(|address| address.ip().is_loopback());
    if !loopback {
        return Err("apns_endpoint: must be http://127.0.0.1:PORT on this machine".to_owned());
    }
    let most = u64::from(MAX_LIFETIME_MINUTES) * 60_000;
    if trial
        .lifetime_ms
        .is_some_and(|ms| !(1_000..=most).contains(&ms))
    {
        return Err(format!("lifetime_ms: must be from 1000 to {most}"));
    }
    Ok(Trial {
        apns_endpoint: trial.apns_endpoint.trim_end_matches('/').to_owned(),
        lifetime: trial.lifetime_ms.map(Duration::from_millis),
        dial: trial.dial,
    })
}

/// The host's own name without its domain.
fn host_name() -> String {
    let system = rustix::system::uname();
    let full = system.nodename().to_string_lossy();
    let short = full.split('.').next().unwrap_or_default();
    let (name, _) = text::cut(&text::clean_line(short), MAX_NAME);
    if name.is_empty() {
        "host".to_owned()
    } else {
        name
    }
}

/// This origin's P-256 key. Its public half names the host everywhere, so the
/// same host keeps its identity over restarts and renames.
#[derive(Clone)]
pub struct Identity {
    key: SigningKey,
    public: PublicKey,
}

impl fmt::Debug for Identity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Identity({:?})", self.host())
    }
}

impl Identity {
    /// Loads the key, or makes one on the first start. Two processes that start
    /// together end up with the same key.
    pub fn load_or_create(state: &StateDir) -> Result<Self> {
        if let Some(identity) = Self::load(state)? {
            return Ok(identity);
        }
        loop {
            // Random bytes are no valid key with odds of about 2^-32.
            let scalar: [u8; 32] = random::bytes()?;
            if SigningKey::from_slice(&scalar).is_ok() {
                state.create_private(IDENTITY, &scalar)?;
                break;
            }
        }
        Self::load(state)?.ok_or(crate::Error::NotFound("identity key"))
    }

    /// The key of this host, if it has one.
    pub fn load(state: &StateDir) -> Result<Option<Self>> {
        let Some(scalar) = state.read(IDENTITY, 32)? else {
            return Ok(None);
        };
        // A damaged key is an error: a silent new one would be another host. The
        // length counts too, because the library would fill up a shorter key.
        let whole = <[u8; 32]>::try_from(scalar.as_slice()).ok();
        let key = whole
            .and_then(|scalar| SigningKey::from_slice(&scalar).ok())
            .ok_or_else(|| {
                let source = IoError::new(ErrorKind::InvalidData, "it is not a P-256 key");
                paths::failed("use", &state.path().join(IDENTITY))(source)
            })?;
        let point = key.verifying_key().to_sec1_point(false);
        let public = PublicKey::from_point(point.as_bytes())?;
        Ok(Some(Self { key, public }))
    }

    pub fn host(&self) -> HostId {
        session::host_id(&self.public)
    }

    pub fn public(&self) -> &PublicKey {
        &self.public
    }

    /// 64 bytes `r || s` as base64url, like a device signs.
    pub fn sign(&self, message: &[u8]) -> String {
        trust::sign(&self.key, message)
    }
}

//! `config.toml` and this origin's identity key (docs/bell.md, "Operating it").
//! A key the program does not know is an error, so a typing mistake cannot
//! leave a weaker policy in force unnoticed.

use crate::{Result, paths, paths::StateDir, random};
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
    framed,
    id::HostId,
    text,
    trust::{self, Level, PublicKey},
};

const FILE: &str = "config.toml";
const MAX_FILE: usize = 64 * 1024;
const IDENTITY: &str = "identity.key";
const DEFAULT_PORT: u16 = 7444;
const DEFAULT_LIFETIME_MINUTES: u32 = 24 * 60;
/// Longer than a week and nobody remembers what the question was about.
const MAX_LIFETIME_MINUTES: u32 = 7 * 24 * 60;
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
    pub trial: Option<Trial>,
}

/// What the owner decided about answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    /// What allowing one ordinary tool call must prove.
    pub allow: Level,
    /// How long a question may be answered.
    pub lifetime: Duration,
    /// Whether answers may be typed into terminals.
    pub screen_channel: bool,
    /// Patterns of dangerous calls, in addition to the built-in ones.
    pub high_risk: Vec<String>,
}

/// Set by the test runner only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    /// A stand-in for Apple's server on this machine: `http://127.0.0.1:PORT`.
    pub apns_endpoint: String,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
struct File {
    role: Role,
    name: Option<String>,
    listen: Option<SocketAddr>,
    policy: FilePolicy,
    trial: Option<FileTrial>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FilePolicy {
    allow: Level,
    lifetime_minutes: u32,
    screen_channel: bool,
    high_risk: Vec<String>,
}

impl Default for FilePolicy {
    fn default() -> Self {
        Self {
            allow: Level::Unlocked,
            lifetime_minutes: DEFAULT_LIFETIME_MINUTES,
            screen_channel: false,
            high_risk: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTrial {
    apns_endpoint: String,
}

impl Config {
    /// Reads `config.toml`; without one, every default applies.
    pub fn load(state: &StateDir) -> Result<Self> {
        let bytes = state.read(FILE, MAX_FILE)?.unwrap_or_default();
        Self::parse(&bytes).map_err(|reason| {
            let source = IoError::new(ErrorKind::InvalidData, reason);
            paths::failed("use", &state.path().join(FILE))(source)
        })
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
            policy: Policy {
                allow: policy.allow,
                lifetime: Duration::from_secs(u64::from(policy.lifetime_minutes) * 60),
                screen_channel: policy.screen_channel,
                high_risk: policy.high_risk,
            },
            trial: file.trial.map(checked_trial).transpose()?,
        })
    }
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
    if loopback {
        Ok(Trial {
            apns_endpoint: trial.apns_endpoint.trim_end_matches('/').to_owned(),
        })
    } else {
        Err("apns_endpoint: must be http://127.0.0.1:PORT on this machine".to_owned())
    }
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
        HostId::from_bytes(framed::sha256(&self.public.point()))
    }

    pub fn public(&self) -> &PublicKey {
        &self.public
    }

    /// 64 bytes `r || s` as base64url, like a device signs.
    pub fn sign(&self, message: &[u8]) -> String {
        trust::sign(&self.key, message)
    }
}

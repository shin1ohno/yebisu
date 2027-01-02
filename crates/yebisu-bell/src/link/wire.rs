//! What the two ends say to each other.
//!
//! ```text
//! satellite                                   hub
//! GET /v1/link, Upgrade: yebisu-bell-link  ->
//!                                          <- 101, Hello
//! Proof                                    ->
//!                                          <- Verdict: welcome with Known, or refused
//! Event 1: a snapshot, Event 2, ...        ->
//! Refuses, whenever that changes           ->
//!                                          <- Known 3, whenever something of it changes
//! Holds 3                                  ->
//!                                          <- Ask 7
//! Reply 7                                  ->
//! Lines                                    ->
//!                                          <- Took
//! ```
//!
//! A `Proof` with the token of a join code is answered and then the connection
//! ends; the satellite comes back as a linked host.

use crate::{
    devices::{DeviceKind, Endorsement, Voucher},
    link,
    origin::{Changes, Input, OriginEvent, Screen},
};
use serde::{Deserialize, Serialize};
use std::fmt;
use yebisu_bell_core::{
    answer::Answer,
    desk::Outcome,
    id::{DeviceId, HostId, QuestionId},
    record::Event,
    trust::{DeviceKeys, PublicKey},
};

pub(super) const VERSION: u8 = 1;
pub(super) const PATH: &str = "/v1/link";
/// The name of the protocol in the `Upgrade` header.
pub(super) const PROTOCOL: &str = "yebisu-bell-link";

/// The first word of the hub.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Hello {
    pub v: u8,
    pub hub: HostId,
    /// 32 bytes, base64url; new for every connection.
    pub nonce: String,
}

/// Who the satellite is, signed over the hub's nonce.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Proof {
    pub v: u8,
    pub host: HostId,
    pub identity: PublicKey,
    pub signature: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Verdict {
    Welcome(Box<Known>),
    Refused(Why),
}

/// Why the hub does not let a host in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The signature is not one of the host it names.
    BadProof,
    /// It could not write down the new host.
    Failed,
    Full,
    /// The code was used, or is too old, or was never one.
    NoSuchCode,
    /// Another host has that name.
    NameTaken,
    /// This host was never linked, or was unlinked.
    NotLinked,
    OtherVersion,
    #[serde(other)]
    Other,
}

impl fmt::Display for Why {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::BadProof => "this host could not prove its identity",
            Self::Failed => "it could not write down this host",
            Self::Full => "it has as many linked hosts as it can show",
            Self::NameTaken => {
                "another host there has this host's name; write another `name` into config.toml \
                 and use the code again"
            }
            Self::NoSuchCode => "the code was already used or is too old",
            Self::NotLinked => "this host is not linked (any more)",
            Self::OtherVersion => "it runs another version of yebisu-bell",
            Self::Other => "it did not say why",
        })
    }
}

/// What a satellite must know of its hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Known {
    pub name: String,
    /// What the hub calls this satellite, since it joined.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub called: Option<String>,
    /// `https://ADDRESS:PORT`, best first.
    pub addresses: Vec<String>,
    pub devices: Vec<Listed>,
    /// Counts these lists in one connection. A satellite that gets one says
    /// [`FromSatellite::Holds`]; an older hub could not read that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    /// The newest devices that the hub's owner removed, [`MAX_TOLD`] at most. A
    /// satellite that was away may never have heard of one, and the hub's list
    /// may one day come from a backup.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<DeviceId>,
}

/// Removed devices in one [`Known`].
pub(super) const MAX_TOLD: usize = 256;

/// One paired device, as the hub lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Listed {
    pub device: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub keys: DeviceKeys,
    /// This host seals nothing. A signature and the digits cover it.
    pub seal: PublicKey,
    /// The phone that enrolled this watch, and its signature under that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrolled_by: Option<DeviceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voucher: Option<Voucher>,
    /// Signatures of other devices, one of each at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endorsements: Vec<Endorsement>,
}

/// A message of the hub, and when it was sent on the hub's clock for ages.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Sent<T> {
    pub at: u64,
    pub say: T,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FromHub {
    Alive,
    /// Replaces the last one. It comes before the first request, and a change
    /// before any request that follows it.
    Known(Box<Known>),
    Ask {
        id: u64,
        ask: Ask,
    },
    /// Every line up to this number is in the hub's record.
    Took(u64),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Ask {
    Answer(Box<Answer>),
    Evidence(QuestionId),
    Changes(QuestionId),
    Screen {
        agent: String,
        since: Option<u64>,
        wait_ms: u64,
    },
    Input {
        /// Who types. An older hub did not say, and then nothing is typed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<DeviceId>,
        agent: String,
        input: Input,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FromSatellite {
    Alive,
    /// `n` counts from 1 in every connection, without a hole.
    Event {
        n: u64,
        event: OriginEvent,
    },
    Reply {
        id: u64,
        reply: Reply,
    },
    /// The devices on the hub's list whose answers do not count at this host;
    /// replaces the last one.
    Refuses(Vec<DeviceId>),
    /// From now on nobody counts here who is not on the hub's list of this
    /// number, also after a restart.
    Holds(u64),
    /// At most [`BATCH`] lines; the next ones come after `Took`.
    Lines(Vec<Copied>),
}

pub(super) const BATCH: usize = 64;

/// A line of the satellite's record. The hub gives it a number and a time of
/// its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Copied {
    pub seq: u64,
    pub at_ms: u64,
    /// How long ago that was; the two wall clocks may be hours apart.
    pub ago_ms: u64,
    pub event: Event,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reply {
    Decided(Outcome),
    Evidence(String),
    Changes(Changes),
    Screen(Screen),
    Typed,
    Failed(Trouble),
}

/// An error of the other host, as far as it matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Trouble {
    Busy,
    Changes,
    NotFound,
    Refused,
    Terminal,
    Undecided,
    Unreachable,
    Unsupported,
}

impl From<crate::Error> for Trouble {
    fn from(error: crate::Error) -> Self {
        use crate::Error;
        match error {
            Error::Busy | Error::Stopped(_) => Self::Busy,
            Error::Changes(_) => Self::Changes,
            Error::Herdr(_) => Self::Terminal,
            Error::NotFound(_) => Self::NotFound,
            Error::Refused(_) => Self::Refused,
            Error::Undecided => Self::Undecided,
            Error::Unsupported(_) => Self::Unsupported,
            _ => Self::Unreachable,
        }
    }
}

impl From<Trouble> for crate::Error {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Busy => Self::Busy,
            Trouble::Changes => link::Error::FarChanges.into(),
            Trouble::NotFound => Self::NotFound("question or agent on that host"),
            Trouble::Refused => Self::Refused("that host refused it"),
            Trouble::Terminal => link::Error::FarTerminal.into(),
            Trouble::Undecided => Self::Undecided,
            Trouble::Unreachable => Self::HostUnreachable,
            Trouble::Unsupported => Self::Unsupported("that host cannot do this"),
        }
    }
}

//! `control.sock`: how the commands of `yebisu-bell` reach the running program.
//! One request per connection, answered by one or more replies, each a line of
//! JSON. A reply is also what `--json` prints.
//!
//! The socket is in the private state directory, so only this user gets here,
//! and this user can already read every key of this program. What stays apart is
//! the wish to pair: the six digits are asked for and never shown, because
//! whoever would only confirm them would not compare them.
//!
//! - `server`: the program's side; [`client`]: the command's side, without a
//!   runtime.

pub mod client;
mod server;

pub(crate) use server::{Side, Socket};

use crate::{
    apns::Reply as Apple,
    devices::Unfinished,
    link::{HubDevice, Linked},
    serve::{DeviceStatus, Status, Told},
};
use serde::{Deserialize, Serialize};
use yebisu_bell_core::{
    id::{DeviceId, HostId, QuestionId},
    record::PushStatus,
};

/// The socket's name in the state directory.
pub const SOCKET: &str = "control.sock";
/// Longer than any request; replies are read without a limit, because the
/// program behind the socket is this very one.
const MAX_REQUEST: usize = 4_096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "do")]
pub enum Request {
    Status,
    Devices,
    /// Revokes this device and the watches it enrolled.
    Revoke {
        device: DeviceId,
    },
    /// Opens a pairing. `address` picks one of the hub's addresses. The pairing
    /// ends with the connection.
    Pair {
        address: Option<String>,
    },
    AskTest,
    ApnsCheck,
    /// Opens a join code. It ends with the connection.
    LinkNew,
    /// The hosts that joined this hub.
    Links,
    /// On the hub: takes a linked host out.
    Unlink {
        host: HostId,
    },
    /// On a satellite: joins the hub of this code.
    Join {
        code: String,
    },
    /// On a satellite: forgets the hub.
    Leave,
    /// On a satellite: the answers of this device count from now on. `check`
    /// has the digits that stood in its list.
    Accept {
        device: DeviceId,
        check: String,
    },
}

/// What the person types while a device waits to be paired.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The six digits the device shows.
    Digits(String),
    No,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "is")]
pub enum Reply {
    Status(Box<Status>),
    Devices {
        devices: Vec<DeviceStatus>,
        /// Removed ones that the disk still has.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unfinished: Vec<Unfinished>,
    },
    Revoked(Revoked),
    /// The pairing is open: show this.
    Code {
        link: String,
        qr: String,
        address: String,
        lifetime_ms: u64,
    },
    /// A device has used the code and shows six digits. The next line from the
    /// command is a [`Verdict`].
    Claimed {
        name: String,
        kind: String,
    },
    Paired {
        device: DeviceId,
    },
    /// The test question is open.
    Asked {
        question: QuestionId,
    },
    TestOver(Told),
    Apns(Checked),
    /// Another host may join with this code.
    JoinCode {
        code: String,
        lifetime_ms: u64,
        /// The hub has no address that is sure to stay.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        only_local: bool,
    },
    /// It did.
    Linked {
        host: HostId,
        name: String,
    },
    Links {
        links: Vec<Linked>,
    },
    Unlinked {},
    /// This host has a hub now. The answers of these devices count here.
    Joined {
        hub: String,
        devices: Vec<HubDevice>,
    },
    /// The devices of the hub, on a satellite.
    HubDevices {
        devices: Vec<HubDevice>,
    },
    Accepted {},
    /// Nothing was done, or not all of it; the text is for the person.
    Failed {
        error: String,
    },
}

/// What came of a removal. The devices have no right at this host any more.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoked {
    /// The device, and the watches it had enrolled.
    pub devices: Vec<DeviceId>,
    /// The disk does not have all of it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<Halfway>,
    /// An answer or input of it was under way at an agent of this host, and its
    /// end was not seen in time: it may still arrive.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
    /// It is `busy` because this program has started again just now and does not know
    /// what the run before had begun.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restarted: bool,
    /// Linked hosts that are connected, or were just now, and did not confirm the
    /// removal in time.
    /// An answer or input that was on its way there may still take effect.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub silent: Vec<String>,
    /// Linked hosts that are not connected. No answer counts there until they
    /// have heard of the removal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Halfway {
    /// Whether the removal would outlast a restart already now.
    pub lasts: bool,
    pub why: String,
}

/// What Apple said to a push for a token that nobody has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    /// Apple knows the key and the team. It names a wrong topic only when a
    /// real device is told something.
    pub accepted: bool,
    pub status: PushStatus,
    pub reason: Option<String>,
    pub topic: String,
    pub environment: String,
}

impl Checked {
    pub(crate) fn new(sender: &crate::apns::Sender, reply: Apple) -> Self {
        use crate::apns::{Host, Verdict as Said};
        Self {
            // Apple looks at the token last: that it is the only complaint left
            // is the good answer.
            accepted: matches!(reply.verdict, Said::Accepted | Said::BadToken),
            status: reply.status(),
            reason: reply.reason,
            topic: sender.topic().to_owned(),
            environment: match sender.environment() {
                Host::Production => "production",
                Host::Sandbox => "sandbox",
            }
            .to_owned(),
        }
    }
}

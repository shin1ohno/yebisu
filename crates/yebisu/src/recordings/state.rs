//! What the screens read: the latest state of every host's copy, and the
//! joined report. Workers build these and put an `Arc` into a mailbox; the UI
//! thread only takes a pointer out.
use std::sync::Arc;
use yebisu_recall::{
    model::{HostId, Moment, Origin, TerminalUid},
    report::FullReport,
    sync::{Action, Health, Refusal},
};

/// A saved host as the app knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Host {
    /// `user@host[:port]`, the app's identity of a host.
    pub(crate) target: String,
    /// The name the owner gave it, or the target.
    pub(crate) name: String,
}

/// What the app's lifecycle allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Run {
    /// In front: connect and fetch.
    On,
    /// Off screen in time the system lent: what is connected goes on, and
    /// nothing new connects.
    Hold,
    /// The app is about to be suspended, or the hosts are not loaded yet.
    #[default]
    Off,
}

/// Everything the screens show about the copies on this iPad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    /// Grows with every change, so a view can tell a new state quickly.
    pub(crate) revision: u64,
    pub(crate) shelf: Shelf,
    /// In the order of the saved hosts.
    pub(crate) hosts: Vec<HostState>,
    pub(crate) stored_bytes: u64,
    pub(crate) limit_bytes: u64,
}

/// Whether the copies on this iPad can be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shelf {
    #[default]
    Opening,
    Open,
    /// The iPad is locked and its Keychain gives no key: this passes.
    Locked,
    /// The Keychain has no key although there are files. Nothing can read
    /// them any more; `Recordings::start_over` deletes them.
    KeyLost,
    /// The disk or the Keychain refused.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostState {
    pub(crate) target: String,
    pub(crate) name: String,
    /// The recorder's identity, once it has answered.
    pub(crate) id: Option<HostId>,
    pub(crate) sync: Sync,
    /// As the host said it last.
    pub(crate) health: Option<Health>,
    /// When everything the host had was named here; this iPad's clock.
    pub(crate) last_synced: Option<Moment>,
    pub(crate) stored_bytes: u64,
    /// What of its text the search does not have.
    pub(crate) absent: Absent,
    /// Those with a replay on the host or here, the newest first.
    pub(crate) terminals: Arc<[Shown]>,
}

/// Text that a host has named and that cannot be searched here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Absent {
    /// Bytes of files that are still to come.
    pub(crate) bytes: u64,
    /// Files that do not read, and those that only a newer app does.
    pub(crate) unread: u32,
    pub(crate) newer: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sync {
    /// Nothing runs: the app is off screen, or the host's turn has not come.
    Off,
    /// No `yebisu-recorder` on the host.
    NotInstalled,
    Connecting,
    /// Bytes of what is being fetched now, not of all the host has.
    Syncing {
        done: u64,
        total: u64,
    },
    UpToDate,
    /// Tried again on its own at `until` (this iPad's clock), or, without
    /// one, only after `Recordings::retry` or a change by the owner.
    Waiting {
        why: Why,
        until: Option<Moment>,
    },
    /// The iPad is locked: no key for the store, or none to sign in with.
    Locked,
}

impl Sync {
    /// A line to the host is open, or was a moment ago: what is missing comes on
    /// its own.
    pub(crate) fn is_live(&self) -> bool {
        match self {
            Self::Connecting | Self::Syncing { .. } | Self::UpToDate => true,
            Self::Waiting { why, until: None } => {
                matches!(why, Why::Full | Why::Damaged | Why::Newer)
            }
            Self::Off | Self::NotInstalled | Self::Waiting { .. } | Self::Locked => false,
        }
    }
}

/// Why a host is not being synced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// No connection, or it was lost.
    Unreachable,
    /// The host refused this iPad's key.
    Auth,
    /// The host key is not pinned, or it changed.
    Untrusted,
    /// The recorder speaks no version this app knows.
    Version,
    /// What came was not what the recorder promised.
    Damaged,
    /// Some of its files only a newer app can read. The rest is here.
    Newer,
    /// The limit is reached and nothing older is left to give up.
    Full,
    /// This iPad's disk refused.
    Disk,
    /// It is the same machine as this saved host, which is synced instead.
    SameAs(String),
}

/// One recorded terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) uid: TerminalUid,
    /// The name or the title; the address when it has neither. Empty while
    /// nothing of the terminal but its times is known here.
    pub(crate) name: String,
    pub(crate) address: String,
    pub(crate) program: String,
    pub(crate) origin: Origin,
    pub(crate) from: Moment,
    pub(crate) to: Moment,
    /// Bytes of its replay: here, and all that the host offers.
    pub(crate) stored_bytes: u64,
    pub(crate) offered_bytes: u64,
    /// Its recording is paused, as far as the recording itself says or the host
    /// confirmed to this iPad. A pause made elsewhere shows with the next
    /// segment, up to 10 minutes later.
    pub(crate) paused: bool,
    /// Shown until the app ends; nothing of it is stored any more.
    pub(crate) forgotten: bool,
    /// What the owner asked last, and how that went.
    pub(crate) control: Option<Control>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Control {
    pub(crate) action: Action,
    pub(crate) step: Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Sent when the host is connected; kept until then.
    Asking,
    Done,
    Refused(Refusal),
}

/// The answer to `Recordings::request_report`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Night {
    pub(crate) revision: u64,
    /// The period asked for.
    pub(crate) from: Moment,
    pub(crate) to: Moment,
    /// All hosts' reports as one.
    pub(crate) joined: Arc<FullReport>,
    pub(crate) hosts: Vec<HostNight>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HostNight {
    pub(crate) target: String,
    pub(crate) name: String,
    /// The newest one received, which may be of another period than the one
    /// asked for: compare its `from` and `to`.
    pub(crate) report: Option<Arc<FullReport>>,
    /// When it was computed, on this iPad's clock.
    pub(crate) received_at: Option<Moment>,
    /// The host has not answered for this period yet.
    pub(crate) asking: bool,
}

impl Night {
    /// The host whose terminal a row or a lane is about.
    pub(crate) fn host_of(&self, uid: TerminalUid) -> Option<&HostNight> {
        self.hosts.iter().find(|host| {
            host.report
                .as_ref()
                .is_some_and(|report| report.lanes.iter().any(|lane| lane.uid == uid))
        })
    }
}

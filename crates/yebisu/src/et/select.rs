//! Which transport a Herdr 2 dial takes (E2a). A pure decision over what
//! the dial knows; `transport.rs` gathers the facts and acts on it.
//!
//! The order matters for the default: a host without an ET setting decides
//! SSH before anything else is looked at, so its dial resolves no name and
//! touches nothing of ET (acceptance: SSH unchanged). The dial resolves one
//! name, once: the host's ET destination, else under no limit the host's own
//! address (`HostEt::name_for`). The host's destination limit applies to the
//! answer only (`destination::pick`), whichever name it came from.
use super::destination::{Destination, HostEt, Limit, pick};
use std::{
    io,
    net::{SocketAddr, SocketAddrV4},
};

/// Why a dial took SSH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// The host has no ET setting: the default.
    NotChosen,
    /// No ET client is linked into this build (`seam::client`).
    Unavailable,
    /// The host is reached through jumps, which ET does not cross
    /// (ET:docs/protocol.md:248-258).
    Jumps,
    /// A history QA run observes the SSH stream.
    HistoryQa,
    /// The server side cut the host's ET link too often (`pinning.rs`).
    Pinned,
    /// The host's previous ET link was lost: this dial is a fresh SSH one.
    AfterLoss,
    /// The owner's revisions cannot be read, so a session could not be
    /// revoked when they change.
    NoRevisions,
    /// The destination did not resolve.
    Unresolved,
    /// The destination resolved, but not inside 100.64.0.0/10, and the host
    /// is limited to Tailscale.
    OutsideTailnet,
    /// The destination resolved to no address ET may dial, and the host has
    /// no limit: IPv6 only, or only classes ET never dials (loopback,
    /// 0.0.0.0/8, link-local, multicast, reserved). Also a host without a
    /// destination of its own whose own address is IPv6: nothing resolves.
    NoUsableAddress,
}

impl Why {
    /// The diagnostics code of a fallback, `None` for the default.
    pub(crate) fn code(self) -> Option<&'static str> {
        match self {
            Self::NotChosen => None,
            Self::Unavailable => Some("et_ssh_unavailable"),
            Self::Jumps => Some("et_ssh_jumps"),
            Self::HistoryQa => Some("et_ssh_history_qa"),
            Self::Pinned => Some("et_ssh_pinned"),
            Self::AfterLoss => Some("et_ssh_after_loss"),
            Self::NoRevisions => Some("et_ssh_no_revisions"),
            Self::Unresolved => Some("et_ssh_unresolved"),
            Self::OutsideTailnet => Some("et_ssh_outside_tailnet"),
            Self::NoUsableAddress => Some("et_ssh_no_usable_address"),
        }
    }
}

/// The transport of one dial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Ssh(Why),
    /// ET at this address, which the host's limit allowed.
    Et(SocketAddrV4),
}

/// What a dial knows about its host.
pub(crate) struct Facts<'a> {
    /// The saved target, `user@host[:port]`; its host part is the name a
    /// setting without a destination resolves.
    pub(crate) target: &'a str,
    /// The host's ET setting; `None` is the default, SSH.
    pub(crate) et: Option<&'a HostEt>,
    pub(crate) client: bool,
    pub(crate) jumps: bool,
    pub(crate) history_qa: bool,
    pub(crate) pinned: bool,
    pub(crate) after_loss: bool,
    pub(crate) revisions: bool,
}

/// The transport for `facts`; `resolve` runs only when every other check
/// allows ET, and then once.
pub(crate) fn choose(
    facts: &Facts<'_>,
    resolve: impl FnOnce(&Destination) -> io::Result<Vec<SocketAddr>>,
) -> Choice {
    let Some(et) = facts.et else {
        return Choice::Ssh(Why::NotChosen);
    };
    let refused = [
        (!facts.client, Why::Unavailable),
        (facts.jumps, Why::Jumps),
        (facts.history_qa, Why::HistoryQa),
        (facts.pinned, Why::Pinned),
        (facts.after_loss, Why::AfterLoss),
        (!facts.revisions, Why::NoRevisions),
    ];
    if let Some((_, why)) = refused.into_iter().find(|(refuses, _)| *refuses) {
        return Choice::Ssh(why);
    }
    let unqualified = match et.limit() {
        Limit::Tailscale => Why::OutsideTailnet,
        Limit::Any => Why::NoUsableAddress,
    };
    let Some(name) = et.name_for(facts.target) else {
        return Choice::Ssh(unqualified);
    };
    match resolve(&name) {
        Ok(addresses) => pick(addresses, et.limit()).map_or(Choice::Ssh(unqualified), Choice::Et),
        Err(_) => Choice::Ssh(Why::Unresolved),
    }
}

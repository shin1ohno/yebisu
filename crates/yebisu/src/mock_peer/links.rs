//! L66: the peer of the link tests. Its frames show the link fixture after a
//! resize, as the Simulator's `YEBISU_URL_TAP_QA` peer does.
use super::{Client, ClientMessage, connect_gated};
use std::{
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

pub(crate) fn connect_links() -> crate::Result<(Client, Receiver<ClientMessage>)> {
    connect_gated(1, false, "links", None)
}

/// `connect_links`, but each `pane.link.resolve` is answered only once the
/// test sends a release: a test that looks at the waiting state is not raced
/// by the peer's answer. Dropping the sender releases every request.
pub(crate) fn connect_links_held() -> crate::Result<(Client, Receiver<ClientMessage>, Sender<()>)> {
    let (release, gate) = channel();
    connect_gated(1, false, "links", Some(gate))
        .map(|(client, receipts)| (client, receipts, release))
}

/// Waits for one release, no longer than a test waits for its answer.
pub(super) fn hold(gate: Option<&Receiver<()>>) {
    if let Some(gate) = gate {
        let _ = gate.recv_timeout(Duration::from_secs(30));
    }
}

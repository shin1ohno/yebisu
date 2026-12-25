//! The kept connection to one of Apple's two environments, and the line of
//! pushes that wait for a free stream on it.
//!
//! Adapted from the pinned fork's `crates/sheprd-apns/src/send.rs` (see
//! PROVENANCE.tsv). Changed: one connection per environment, a connection that
//! let a push time out is never used again, and the line.
//!
//! Apple allows a single stream until one request has proved the key, and names
//! the limit in the connection's settings, where it may change. Pushes wait here
//! and not inside hyper, because here one can still be called back, and there is
//! never a doubt whether it left this host.

use super::{
    Host,
    connect::{Dialer, Opened},
};
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

/// How long the first in line trusts its last look at the limit. A stream that
/// ends wakes it; a limit that Apple raised does not.
const LOOK_AGAIN: Duration = Duration::from_millis(10);

#[derive(Default)]
pub(super) struct Lane {
    kept: Mutex<Option<Arc<Connection>>>,
    /// Held while connecting, so a burst of pushes opens one connection.
    dialing: tokio::sync::Mutex<()>,
    /// Apple said that the key does not belong to this environment.
    refuses_key: AtomicBool,
}

impl Lane {
    fn kept(&self) -> MutexGuard<'_, Option<Arc<Connection>>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current(&self) -> Option<Arc<Connection>> {
        self.kept().clone().filter(|kept| kept.is_usable())
    }

    /// The kept connection, or a new one. The error is one word for the record.
    pub(super) async fn open(
        &self,
        dialer: &Dialer,
        host: Host,
    ) -> Result<Arc<Connection>, &'static str> {
        if let Some(open) = self.current() {
            return Ok(open);
        }
        let _dialing = self.dialing.lock().await;
        if let Some(open) = self.current() {
            return Ok(open);
        }
        let connection = Arc::new(Connection {
            opened: dialer.dial(host).await?,
            taken: AtomicUsize::new(0),
            line: tokio::sync::Mutex::default(),
            left: Notify::new(),
            given_up: AtomicBool::new(false),
        });
        *self.kept() = Some(connection.clone());
        Ok(connection)
    }

    /// Stops using a connection. Requests already on it run to their own end;
    /// its successor, if there is one, is spared.
    pub(super) fn give_up(&self, connection: &Arc<Connection>) {
        connection.given_up.store(true, Ordering::SeqCst);
        self.kept().take_if(|kept| Arc::ptr_eq(kept, connection));
    }

    pub(super) fn refuse_key(&self) {
        self.refuses_key.store(true, Ordering::SeqCst);
    }

    pub(super) fn refuses_key(&self) -> bool {
        self.refuses_key.load(Ordering::SeqCst)
    }
}

pub(super) struct Connection {
    opened: Opened,
    /// Streams in use by pushes of this process.
    taken: AtomicUsize,
    /// Held by the push that is first in line. Fair, so nobody waits forever.
    line: tokio::sync::Mutex<()>,
    left: Notify,
    given_up: AtomicBool,
}

impl Connection {
    fn is_usable(&self) -> bool {
        !self.given_up.load(Ordering::SeqCst) && !self.opened.requests.is_closed()
    }

    /// Waits for a free stream. Nothing when the connection ended meanwhile.
    pub(super) async fn enter(self: Arc<Self>) -> Option<Stream> {
        {
            let _first = self.line.lock().await;
            loop {
                if !self.is_usable() {
                    return None;
                }
                // Only the first in line adds, so the limit cannot be passed.
                if self.taken.load(Ordering::SeqCst) < (self.opened.limit)() {
                    self.taken.fetch_add(1, Ordering::SeqCst);
                    break;
                }
                // Woken or not, the next look decides.
                let _ = tokio::time::timeout(LOOK_AGAIN, self.left.notified()).await;
            }
        }
        Some(Stream(self))
    }
}

/// The right to one stream, given back when dropped.
pub(super) struct Stream(Arc<Connection>);

impl Stream {
    pub(super) fn connection(&self) -> &Arc<Connection> {
        &self.0
    }

    pub(super) fn requests(&self) -> super::connect::Requests {
        self.0.opened.requests.clone()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.taken.fetch_sub(1, Ordering::SeqCst);
        self.0.left.notify_one();
    }
}

//! What waits for the UI: the newest state, the newest frame of each window,
//! and a bounded queue of events that must all arrive.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use yebisu_scene_wire::HostControl;

use crate::{Doorbell, Shown, Status, Uplink};

/// Events that may wait for the UI. When it is full the link stops reading,
/// so the host has to wait.
pub const MAX_WAITING_EVENTS: usize = 256;

/// An open window of the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWindow {
    pub win: u32,
    /// Untrusted; show it as plain text.
    pub title: String,
    /// It fills the surface. Others choose their own size.
    pub main: bool,
}

/// What the host says about itself. Untrusted; show it as plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    pub version: String,
    pub herdr: String,
}

/// Something that happened once. Answers go to the connection that asked, so
/// a question of an earlier one can no longer be answered by mistake. Take a
/// question off the screen when [`Uplink::is_open`] says that nobody waits.
#[derive(Clone, Debug)]
pub struct Event {
    /// Never `hello`, `window`, `closed`, `cursor` or `pong`: those are state
    /// and are found in [`News`].
    pub control: HostControl,
    pub from: Uplink,
}

/// Everything since the last [`take`](crate::Link::take). Handle the events
/// first, then the windows, then the frames; [`Screen`](crate::Screen) does the
/// last two.
#[derive(Debug, Default)]
pub struct News {
    pub status: Status,
    /// Counts connections, from 1; 0 before the first one.
    pub connection: u64,
    pub host: Option<Arc<Host>>,
    /// The windows of this connection, the one at the back first.
    pub windows: Arc<Vec<OpenWindow>>,
    /// GPUI's name of the pointer's shape.
    pub cursor: Option<Arc<str>>,
    /// The newest frame of each window that has a new one.
    pub frames: Vec<Shown>,
    /// In the order the host sent them.
    pub events: Vec<Event>,
    /// How long the host took to answer the last ping. The bell does not ring
    /// for it.
    pub round_trip: Option<Duration>,
}

#[derive(Debug, Default)]
struct Inbox {
    /// The connection that may write here.
    open: Option<u64>,
    status: Status,
    connection: u64,
    host: Option<Arc<Host>>,
    windows: Arc<Vec<OpenWindow>>,
    cursor: Option<Arc<str>>,
    frames: BTreeMap<u32, Shown>,
    events: VecDeque<Event>,
    round_trip: Option<Duration>,
}

#[derive(Debug, Default)]
pub(crate) struct Mailbox {
    inbox: Mutex<Inbox>,
    room: Condvar,
    pub bell: Doorbell,
}

impl Mailbox {
    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn take(&self) -> News {
        let mut inbox = self.lock();
        let news = News {
            status: inbox.status,
            connection: inbox.connection,
            host: inbox.host.clone(),
            windows: inbox.windows.clone(),
            cursor: inbox.cursor.clone(),
            frames: std::mem::take(&mut inbox.frames).into_values().collect(),
            events: std::mem::take(&mut inbox.events).into(),
            round_trip: inbox.round_trip,
        };
        self.room.notify_all();
        news
    }

    pub fn set_status(&self, status: Status) {
        self.shift_status(|_| status);
    }

    /// Changes the status depending on the one before.
    pub fn shift_status(&self, next: impl FnOnce(Status) -> Status) {
        let mut inbox = self.lock();
        let status = next(inbox.status);
        if inbox.status != status {
            inbox.status = status;
            drop(inbox);
            self.bell.ring();
        }
    }

    /// Lets connection `connection` write, and forgets the state of the one
    /// before. Events that the UI has not seen yet stay, except questions: no
    /// answer would arrive, and the host asks again for what it still needs.
    pub fn open(&self, connection: u64) {
        let mut inbox = self.lock();
        let old = std::mem::take(&mut inbox.frames);
        inbox.open = Some(connection);
        inbox.connection = connection;
        inbox.host = None;
        inbox.windows = Arc::default();
        inbox.cursor = None;
        inbox.round_trip = None;
        inbox.events.retain(|event| {
            use HostControl::{ClipboardRead, Pick};
            !matches!(event.control, ClipboardRead { .. } | Pick { .. })
        });
        drop(inbox);
        drop(old);
    }

    /// Nothing that a thread of this connection still does is seen after this.
    pub fn close(&self) {
        self.lock().open = None;
        self.room.notify_all();
    }

    /// Changes the state for `connection`; `None` when it is over.
    fn change<T>(&self, connection: u64, change: impl FnOnce(&mut Inbox) -> T) -> Option<T> {
        let mut inbox = self.lock();
        if inbox.open != Some(connection) {
            return None;
        }
        let result = change(&mut inbox);
        drop(inbox);
        self.bell.ring();
        Some(result)
    }

    /// The host said something, and answered a ping if `answered` is given.
    /// Only an answer ends a stall. How long it took is there at the next
    /// [`take`](Self::take); it wakes nobody, or every answer would paint the
    /// picture again.
    pub fn online(&self, connection: u64, answered: Option<Duration>) {
        let mut inbox = self.lock();
        let changes = match inbox.status {
            Status::Connecting => true,
            Status::Stalled { .. } => answered.is_some(),
            _ => false,
        };
        if inbox.open != Some(connection) || (!changes && answered.is_none()) {
            return;
        }
        if changes {
            inbox.status = Status::Online;
        }
        inbox.round_trip = answered.or(inbox.round_trip);
        drop(inbox);
        if changes {
            self.bell.ring();
        }
    }

    pub fn host(&self, connection: u64, host: Host) {
        self.change(connection, |inbox| inbox.host = Some(Arc::new(host)));
    }

    pub fn window(&self, connection: u64, window: OpenWindow) {
        self.change(connection, |inbox| {
            // The host counts windows up as they open, and tells of a covered
            // one only once it is seen. So the number says what lies on top,
            // not the order of the messages.
            let windows = Arc::make_mut(&mut inbox.windows);
            let from = windows.partition_point(|open| open.win < window.win);
            let to = windows.partition_point(|open| open.win <= window.win);
            windows.splice(from..to, [window]);
        });
    }

    pub fn closed(&self, connection: u64, win: u32) {
        let gone = self.change(connection, |inbox| {
            Arc::make_mut(&mut inbox.windows).retain(|open| open.win != win);
            inbox.frames.remove(&win)
        });
        // Its acknowledgement takes another lock.
        drop(gone);
    }

    pub fn cursor(&self, connection: u64, style: &str) {
        self.change(connection, |inbox| inbox.cursor = Some(style.into()));
    }

    pub fn frame(&self, shown: Shown) {
        let connection = shown.uplink().connection();
        let old = self.change(connection, |inbox| {
            if let Some(old) = inbox.frames.get(&shown.window()) {
                shown.replaces(old);
            }
            inbox.frames.insert(shown.window(), shown)
        });
        drop(old);
    }

    /// Queues an event. Blocks the reader while the queue is full.
    pub fn event(&self, event: Event) {
        let connection = event.from.connection();
        let mut inbox = self.lock();
        while inbox.open == Some(connection) && inbox.events.len() >= MAX_WAITING_EVENTS {
            inbox = self
                .room
                .wait(inbox)
                .unwrap_or_else(PoisonError::into_inner);
        }
        // Momentum ends once, however many steps found the edge.
        let again = matches!(event.control, HostControl::ScrollEdge { .. })
            && inbox
                .events
                .back()
                .is_some_and(|last| last.control == event.control);
        if inbox.open != Some(connection) || again {
            return;
        }
        inbox.events.push_back(event);
        drop(inbox);
        self.bell.ring();
    }
}

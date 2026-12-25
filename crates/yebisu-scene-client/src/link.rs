//! One link to one host: a thread that dials, watches over the connection and
//! dials again, and the handle the UI holds.
//!
//! Threads: `yebisu-scene-link` for the life of the link, and for each
//! connection `yebisu-scene-read`, `yebisu-scene-write` and, at its end,
//! `yebisu-scene-close`. No method of [`Link`] or [`Uplink`] blocks.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
    time::Instant,
};

use yebisu_scene_wire::{ClientControl, FrameDecoder, Viewport};

use crate::{
    Connect, Doorbell, Error, Fault, Halves, News, Result, Status, Timing, Uplink,
    connect::Close,
    health::{Beat, Health},
    mailbox::Mailbox,
    outbox::Outbox,
    reader::{self, Session},
    writer,
};

/// What `hello` says about this iPad. The link keeps it up to date and says it
/// again on every connection.
#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    /// Of the app.
    pub version: String,
    /// BCP 47.
    pub locale: String,
    pub viewport: Viewport,
    pub dark: bool,
    pub reduce_motion: bool,
}

impl Client {
    fn hello(&self) -> ClientControl {
        let Viewport {
            width,
            height,
            scale,
        } = self.viewport;
        ClientControl::Hello {
            version: self.version.clone(),
            width,
            height,
            scale,
            dark: self.dark,
            locale: self.locale.clone(),
            reduce_motion: self.reduce_motion,
        }
    }
}

/// What the UI wants of the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Run,
    Pause,
    Stop,
}

struct Wishes {
    client: Client,
    want: Want,
    /// Dial now instead of waiting.
    hurry: bool,
    /// The connection that stands, if one does.
    uplink: Option<Uplink>,
}

impl Wishes {
    /// For what `hello` also says: without a connection, or with one that ends
    /// just now, the next `hello` says it.
    fn tell(&self, control: ClientControl) {
        if let Some(uplink) = &self.uplink {
            let _said_by_hello = uplink.push(control);
        }
    }
}

struct Shared {
    wishes: Mutex<Wishes>,
    changed: Condvar,
    mailbox: Arc<Mailbox>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Wishes> {
        self.wishes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what is wanted. The connection ends unless it is still wanted.
    fn want(&self, change: impl FnOnce(&mut Wishes)) {
        let mut wishes = self.lock();
        change(&mut wishes);
        if wishes.want != Want::Run
            && let Some(uplink) = wishes.uplink.take()
        {
            // The reason is not shown: the wish replaces it.
            uplink.end(Fault::Closed);
        }
        self.changed.notify_all();
    }
}

/// The UI's end of a link. Dropping it ends the link without waiting.
pub struct Link {
    shared: Arc<Shared>,
}

impl Link {
    /// Starts to dial.
    pub fn start(client: Client, connect: impl Connect, timing: Timing) -> Result<Self> {
        client.hello().verify()?;
        let shared = Arc::new(Shared {
            wishes: Mutex::new(Wishes {
                client,
                want: Want::Run,
                hurry: false,
                uplink: None,
            }),
            changed: Condvar::new(),
            mailbox: Arc::default(),
        });
        let supervisor = Supervisor {
            shared: shared.clone(),
            connect,
            timing,
            connection: 0,
            epoch: 0,
        };
        spawn("yebisu-scene-link", move || supervisor.run()).map_err(Error::Thread)?;
        Ok(Self { shared })
    }

    /// Rings when [`take`](Self::take) has something new. It holds no part of
    /// the link, so a task may keep it.
    pub fn doorbell(&self) -> Doorbell {
        self.shared.mailbox.bell.clone()
    }

    /// Everything new. Frames that a later one replaced are not in it.
    pub fn take(&self) -> News {
        self.shared.mailbox.take()
    }

    /// The connection that stands now, for messages that belong to no picture,
    /// such as `gallery`. Input goes to [`Shown::uplink`](crate::Shown::uplink).
    pub fn uplink(&self) -> Option<Uplink> {
        let wishes = self.shared.lock();
        wishes.uplink.clone().filter(Uplink::is_open)
    }

    /// Asks for another size or scale; refuses one that no window can have.
    /// The host starts over for it, so let a size [settle](crate::Settled)
    /// first.
    pub fn resize(&self, viewport: Viewport) -> Result<()> {
        viewport.check()?;
        let mut wishes = self.shared.lock();
        if wishes.client.viewport == viewport {
            return Ok(());
        }
        wishes.client.viewport = viewport;
        let Viewport {
            width,
            height,
            scale,
        } = viewport;
        wishes.tell(ClientControl::Resize {
            width,
            height,
            scale,
        });
        Ok(())
    }

    /// The appearance of the system.
    pub fn set_appearance(&self, dark: bool, reduce_motion: bool) {
        let mut wishes = self.shared.lock();
        let client = &mut wishes.client;
        if (client.dark, client.reduce_motion) != (dark, reduce_motion) {
            (client.dark, client.reduce_motion) = (dark, reduce_motion);
            wishes.tell(ClientControl::Appearance {
                dark,
                reduce_motion,
            });
        }
    }

    /// Ends the connection until [`resume`](Self::resume): the app is no longer
    /// on the screen, so the host must not think that somebody looks.
    pub fn pause(&self) {
        self.shared.want(|wishes| {
            if wishes.want == Want::Run {
                wishes.want = Want::Pause;
            }
        });
    }

    /// Dials again after [`pause`](Self::pause).
    pub fn resume(&self) {
        self.shared.want(|wishes| {
            if wishes.want == Want::Pause {
                wishes.want = Want::Run;
                wishes.hurry = true;
            }
        });
    }

    /// Dials now instead of later; the person asked for it. Does nothing while
    /// a connection stands.
    pub fn retry(&self) {
        self.shared
            .want(|wishes| wishes.hurry = wishes.uplink.is_none());
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.want(|wishes| wishes.want = Want::Stop);
        self.shared.mailbox.bell.remove();
    }
}

fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(body)
        .map(drop)
}

struct Supervisor<C> {
    shared: Arc<Shared>,
    connect: C,
    timing: Timing,
    /// Counts connections.
    connection: u64,
    /// The highest epoch any connection has used.
    epoch: u32,
}

impl<C: Connect> Supervisor<C> {
    fn run(mut self) {
        let mut failed = 0;
        while self.wanted() {
            self.shared.mailbox.set_status(Status::Connecting);
            let fault = match self.connect.connect() {
                Ok(halves) => {
                    let started = Instant::now();
                    let fault = self.serve(halves);
                    if started.elapsed() >= self.timing.stable {
                        failed = 0;
                    }
                    fault
                }
                Err(fault) => Some(fault),
            };
            match fault {
                Some(fault) => {
                    failed += 1;
                    if self.wait(fault, failed) {
                        failed = 0;
                    }
                }
                None => failed = 0,
            }
        }
    }

    /// Waits while the link is paused; false when it is to stop.
    fn wanted(&self) -> bool {
        let mut wishes = self.shared.lock();
        loop {
            match wishes.want {
                Want::Run => {
                    wishes.hurry = false;
                    return true;
                }
                Want::Stop => return false,
                Want::Pause => {
                    drop(wishes);
                    self.shared.mailbox.set_status(Status::Paused);
                    wishes = self.shared.lock();
                    if wishes.want == Want::Pause {
                        wishes = self.woken(wishes, None);
                    }
                }
            }
        }
    }

    /// Waits before the next attempt; true when the person or the app asked
    /// for it.
    fn wait(&self, fault: Fault, failed: u32) -> bool {
        if self.shared.lock().want != Want::Run {
            return true;
        }
        let until = fault
            .retries()
            .then(|| Instant::now() + self.timing.wait_after(failed));
        let status = match until {
            Some(until) => Status::Waiting {
                fault,
                failed,
                until,
            },
            None => Status::Failed(fault),
        };
        self.shared.mailbox.set_status(status);
        let mut wishes = self.shared.lock();
        while wishes.want == Want::Run && !wishes.hurry {
            if until.is_some_and(|until| Instant::now() >= until) {
                return false;
            }
            wishes = self.woken(wishes, until);
        }
        true
    }

    fn woken<'a>(
        &self,
        wishes: MutexGuard<'a, Wishes>,
        until: Option<Instant>,
    ) -> MutexGuard<'a, Wishes> {
        let changed = &self.shared.changed;
        match until {
            Some(until) => {
                let left = until.saturating_duration_since(Instant::now());
                let woken = changed.wait_timeout(wishes, left);
                woken.unwrap_or_else(PoisonError::into_inner).0
            }
            None => changed.wait(wishes).unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// Runs one connection to its end. `None` when it ended because the link
    /// is no longer wanted.
    fn serve(&mut self, halves: Halves) -> Option<Fault> {
        let Halves {
            read,
            write,
            mut close,
        } = halves;
        let Some((session, hello)) = self.session() else {
            close.cut();
            self.finish(close, false);
            return None;
        };
        let (reading, writing) = (session.clone(), session.clone());
        let threads =
            spawn("yebisu-scene-read", move || reader::run(&reading, read)).and_then(|()| {
                spawn("yebisu-scene-write", move || {
                    writer::run(&writing, write, hello);
                })
            });
        if threads.is_err() {
            session.outbox.end(Fault::Lost);
        }
        let fault = self.watch(&session);
        // Nothing that its threads still do is seen from here on.
        session.mailbox.close();
        close.cut();
        // The UI takes the uplink away when it ends the connection itself.
        let wanted = self.shared.lock().uplink.take().is_some();
        self.epoch = session.decoder().epoch();
        if !wanted {
            self.finish(close, false);
            return None;
        }
        // The reason may take a moment; the loss is told at once.
        session.mailbox.shift_status(|status| match status {
            status if status.is_connected() => Status::Waiting {
                fault,
                failed: 1,
                until: Instant::now() + self.timing.first_wait,
            },
            status => status,
        });
        let told = matches!(fault, Fault::Closed | Fault::Lost);
        Some(self.finish(close, told).unwrap_or(fault))
    }

    /// Everything a connection needs, or `None` when none is wanted any more.
    fn session(&mut self) -> Option<(Session, ClientControl)> {
        // One lock from reading the size to publishing the uplink, so a resize
        // is either in `hello` or queued behind it.
        let mut wishes = self.shared.lock();
        if wishes.want != Want::Run {
            return None;
        }
        // An epoch that ran out needs four billion resizes.
        let epoch = self.epoch.checked_add(1).unwrap_or(1);
        let decoder = FrameDecoder::starting_at(epoch, wishes.client.viewport).ok()?;
        self.connection += 1;
        let session = Session {
            decoder: Arc::new(Mutex::new(decoder)),
            health: Arc::new(Mutex::new(Health::new(self.timing, Instant::now()))),
            outbox: Arc::new(Outbox::default()),
            mailbox: self.shared.mailbox.clone(),
            connection: self.connection,
            timing: self.timing,
        };
        session.mailbox.open(self.connection);
        wishes.uplink = Some(session.uplink());
        let hello = wishes.client.hello();
        Some((session, hello))
    }

    /// Pings, and waits until the connection is over.
    fn watch(&self, session: &Session) -> Fault {
        loop {
            let now = Instant::now();
            let mut health = session.health();
            let beat = health.tick(now);
            let (due, stalled) = (health.due(), health.stalled(now));
            drop(health);
            match beat {
                Beat::Rest => {}
                Beat::Ping(n) => session.outbox.ping(n),
                Beat::Dead => session.outbox.end(Fault::Silent),
            }
            session
                .mailbox
                .shift_status(|status| match (status, stalled) {
                    (Status::Online, Some(since)) => Status::Stalled { since },
                    (Status::Stalled { .. }, None) => Status::Online,
                    (status, _) => status,
                });
            if let Some(fault) = session.outbox.wait_over(due) {
                return fault;
            }
        }
    }

    /// Takes the transport down on a thread of its own: that can take longer
    /// than the person wants to wait for the next connection. Only when the
    /// host ended the stream does the link wait for the reason.
    fn finish(&self, close: Box<dyn Close>, wait: bool) -> Option<Fault> {
        let (tell, told) = mpsc::sync_channel(1);
        let spawned = spawn("yebisu-scene-close", move || {
            // Nobody may be waiting any more.
            let _late = tell.try_send(close.finish());
        });
        if spawned.is_err() || !wait {
            return None;
        }
        told.recv_timeout(self.timing.verdict).ok().flatten()
    }
}

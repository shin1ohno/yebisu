//! A host at the other end of a socket pair, and a UI without a window. Each
//! test uses a part of it.
#![allow(dead_code)]

/// Real frames of herdr-app, recorded for the wire's own tests.
#[path = "../../../yebisu-scene-wire/tests/support/recorded.rs"]
pub mod recorded;

/// Makes a recording of them that yebisu can play.
#[path = "../../../yebisu-scene-wire/tests/support/record.rs"]
pub mod record;

use std::{
    collections::VecDeque,
    future::Future,
    io::Write,
    os::unix::net::UnixStream,
    pin::pin,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
    time::{Duration, Instant},
};

use yebisu_scene_client::{
    Client, Doorbell, Event, Fault, Halves, Link, News, Screen, Shown, Status, Timing,
};
use yebisu_scene_wire::{
    Area, ClientControl, ClientMessage, FrameEncoder, HostControl, Notes, Op, Paint, Rect, Rgba,
    Scene, Viewport, read_message,
};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;
pub type Outcome<T = ()> = Result<T, Failure>;

/// Longer than anything here takes, also on a busy machine.
pub const PATIENCE: Duration = Duration::from_secs(30);

pub const VIEWPORT: Viewport = Viewport {
    width: 200,
    height: 160,
    scale: 2.0,
};

pub fn client() -> Client {
    Client {
        version: "test".to_owned(),
        locale: "ja-JP".to_owned(),
        viewport: VIEWPORT,
        dark: true,
        reduce_motion: false,
    }
}

/// Dials again quickly, and gives up on a silent host only after a while.
pub fn quick() -> Timing {
    Timing {
        ping: Duration::from_millis(200),
        stalled: Duration::from_secs(5),
        silent: Duration::from_secs(20),
        first_wait: Duration::from_millis(10),
        longest_wait: Duration::from_millis(80),
        stable: Duration::from_secs(20),
        verdict: Duration::from_secs(5),
    }
}

/// [`quick`] with one ping at the start: the answer to another one would get
/// into the middle of what the host writes.
pub fn one_ping() -> Timing {
    Timing {
        ping: PATIENCE,
        ..quick()
    }
}

/// The network between the link and the hosts of a test.
#[derive(Clone, Default)]
pub struct Network {
    state: Arc<Mutex<State>>,
    pub dials: Arc<AtomicUsize>,
    pub finished: Arc<AtomicUsize>,
}

#[derive(Default)]
struct State {
    /// The next attempts fail with these.
    faults: VecDeque<Fault>,
    /// Why the next connections will have ended, as the transport knows it.
    verdicts: VecDeque<Option<Fault>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Network {
    pub fn failing(faults: impl IntoIterator<Item = Fault>) -> Self {
        let network = Self::default();
        lock(&network.state).faults.extend(faults);
        network
    }

    pub fn verdict(&self, verdict: Fault) {
        lock(&self.state).verdicts.push_back(Some(verdict));
    }

    /// A link on this network, and where its hosts arrive.
    pub fn link(&self, timing: Timing) -> Outcome<(Ui, mpsc::Receiver<UnixStream>)> {
        let (arrive, hosts) = mpsc::channel();
        let network = self.clone();
        let dial = move || {
            network.dials.fetch_add(1, Ordering::SeqCst);
            if let Some(fault) = lock(&network.state).faults.pop_front() {
                return Err(fault);
            }
            let (ours, theirs) = UnixStream::pair().map_err(|_| Fault::Unreachable)?;
            arrive.send(theirs).map_err(|_| Fault::Unreachable)?;
            let verdict = lock(&network.state).verdicts.pop_front().flatten();
            let finished = network.finished.clone();
            Halves::from_stream(ours, move || {
                finished.fetch_add(1, Ordering::SeqCst);
                verdict
            })
            .map_err(|_| Fault::Unreachable)
        };
        Ok((Ui::new(Link::start(client(), dial, timing)?), hosts))
    }
}

/// The host that serves the next connection.
pub fn arrival(hosts: &mpsc::Receiver<UnixStream>) -> Outcome<Host> {
    let stream = hosts.recv_timeout(PATIENCE)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    Ok(Host {
        stream,
        encoder: None,
        epoch: 0,
        hello: None,
    })
}

/// A link with a host that has greeted it.
pub fn connected() -> Outcome<(Ui, Host, mpsc::Receiver<UnixStream>)> {
    connected_with(quick())
}

pub fn connected_with(timing: Timing) -> Outcome<(Ui, Host, mpsc::Receiver<UnixStream>)> {
    let (ui, hosts) = Network::default().link(timing)?;
    let mut host = arrival(&hosts)?;
    host.greet()?;
    Ok((ui, host, hosts))
}

pub struct Host {
    pub stream: UnixStream,
    pub encoder: Option<FrameEncoder>,
    pub epoch: u32,
    pub hello: Option<ClientControl>,
}

impl Host {
    /// The next message; pings are answered on the way.
    pub fn next(&mut self) -> Outcome<ClientMessage> {
        let end = Instant::now() + PATIENCE;
        loop {
            // A client that has nothing to say still pings.
            if Instant::now() > end {
                return Err("the client says nothing".into());
            }
            let message = read_message(&mut self.stream)?.ok_or("the client left")?;
            let read = ClientMessage::read(&message)?;
            let starts = match &read {
                ClientMessage::Control(ClientControl::Ping { n }) => {
                    self.say(&HostControl::Pong { n: *n })?;
                    continue;
                }
                ClientMessage::Resync(_) => self.encoder.as_ref().map(FrameEncoder::viewport),
                ClientMessage::Control(control) => control.viewport(),
                ClientMessage::Ack(frame) => {
                    if let Some(encoder) = &mut self.encoder {
                        encoder.acknowledge(message.epoch, *frame)?;
                    }
                    None
                }
            };
            if let Some(viewport) = starts {
                assert!(message.epoch > self.epoch, "epochs go up");
                self.epoch = message.epoch;
                match &mut self.encoder {
                    Some(encoder) => encoder.restart(self.epoch, viewport)?,
                    None => self.encoder = Some(FrameEncoder::new(self.epoch, viewport)?),
                }
            }
            return Ok(read);
        }
    }

    /// The next message that is no acknowledgement.
    pub fn control(&mut self) -> Outcome<ClientControl> {
        loop {
            match self.next()? {
                ClientMessage::Control(control) => return Ok(control),
                ClientMessage::Ack(_) => {}
                ClientMessage::Resync(_) => return Err("a resync".into()),
            }
        }
    }

    /// Takes `hello` and opens the main window.
    pub fn greet(&mut self) -> Outcome {
        self.hello = Some(self.control()?);
        self.say(&HostControl::Hello {
            version: "host".to_owned(),
            herdr: "0.1.21".to_owned(),
            wire: 1,
        })?;
        self.open(1, true)
    }

    pub fn open(&mut self, win: u32, main: bool) -> Outcome {
        if main && let Some(encoder) = &mut self.encoder {
            encoder.set_main(win);
        }
        self.say(&HostControl::Window {
            win,
            title: format!("window {win}"),
            main,
        })
    }

    pub fn say(&mut self, control: &HostControl) -> Outcome {
        self.write(&control.to_bytes(self.epoch)?)
    }

    pub fn write(&mut self, bytes: &[u8]) -> Outcome {
        Ok(self.stream.write_all(bytes)?)
    }

    /// The bytes of a picture, to be sent whole or not.
    pub fn encode(&mut self, scene: &Scene, notes: &Notes) -> Outcome<Vec<u8>> {
        let encoder = self.encoder.as_mut().ok_or("no hello yet")?;
        Ok(encoder.encode(scene, notes)?.ok_or("nothing new")?.bytes)
    }

    pub fn show(&mut self, scene: &Scene) -> Outcome {
        let bytes = self.encode(scene, &Notes::default())?;
        self.write(&bytes)
    }

    /// Reads until the encoder may send again.
    pub fn wait_ready(&mut self) -> Outcome {
        while !self.encoder.as_ref().is_some_and(FrameEncoder::is_ready) {
            self.next()?;
        }
        Ok(())
    }
}

/// A picture of `shades` rectangles; the first one says which picture it is.
pub fn picture(win: u32, viewport: Viewport, shade: u8, count: u16) -> Scene {
    let window = Area::window(viewport.width, viewport.height);
    let fill = |at: u16| Op {
        clip: window,
        group: false,
        paint: Paint::Fill {
            rect: Rect {
                x: i32::from(at % viewport.width),
                y: i32::from(at / viewport.width),
                w: 1,
                h: 1,
            },
            color: Rgba::new(if at == 0 { shade } else { 7 }, at as u8, 9, 255),
        },
    };
    Scene {
        window: win,
        width: viewport.width,
        height: viewport.height,
        scale: viewport.scale,
        ops: (0..count.max(1)).map(fill).collect(),
        ..Scene::default()
    }
}

/// The number that [`picture`] was made with.
pub fn shade(shown: &Shown) -> Option<u8> {
    match shown.scene().ops.first()?.paint {
        Paint::Fill { color, .. } => Some(color.r),
        _ => None,
    }
}

/// What the app does with a link, without a window.
pub struct Ui {
    pub link: Link,
    pub bell: Doorbell,
    pub screen: Screen,
    pub events: Vec<Event>,
    pub status: Status,
    /// Every status there was, without repeats.
    pub seen: Vec<Status>,
    /// Every picture taken.
    pub taken: Vec<u8>,
    /// Whether pictures are painted as soon as they are there.
    pub paints: bool,
    pub news: News,
}

impl Ui {
    pub fn new(link: Link) -> Self {
        Self {
            bell: link.doorbell(),
            link,
            screen: Screen::default(),
            events: Vec::new(),
            status: Status::default(),
            seen: Vec::new(),
            taken: Vec::new(),
            paints: true,
            news: News::default(),
        }
    }

    pub fn take(&mut self) {
        let mut news = self.link.take();
        self.status = news.status;
        if self.seen.last() != Some(&news.status) {
            self.seen.push(news.status);
        }
        self.taken.extend(news.frames.iter().filter_map(shade));
        self.news = News {
            status: news.status,
            connection: news.connection,
            host: news.host.clone(),
            windows: news.windows.clone(),
            cursor: news.cursor.clone(),
            frames: Vec::new(),
            events: Vec::new(),
            round_trip: news.round_trip,
        };
        let events = std::mem::take(&mut news.events);
        self.events.extend(events);
        self.screen.update(news);
        if self.paints && self.screen.is_live() {
            for shown in self.screen.layers() {
                shown.painted();
            }
        }
    }

    /// Takes news until `done`; the names of the statuses seen if it never is.
    pub fn until(&mut self, done: impl Fn(&Self) -> bool) -> Outcome {
        let end = Instant::now() + PATIENCE;
        loop {
            self.take();
            if done(self) {
                return Ok(());
            }
            if rung(&self.bell, end) != Some(true) {
                return Err(format!("it never happened; {:?}", self.seen).into());
            }
        }
    }

    pub fn until_shade(&mut self, wanted: u8) -> Outcome {
        self.until(|ui| ui.shade() == Some(wanted))
    }

    /// Of the live picture in front.
    pub fn shade(&self) -> Option<u8> {
        self.screen.front().and_then(|shown| shade(shown))
    }

    /// Of everything on the screen, live or not, the back first.
    pub fn shades(&self) -> Vec<u8> {
        let layers = self.screen.layers().iter();
        layers.filter_map(|shown| shade(shown)).collect()
    }
}

/// Waits for the bell on this thread; `None` when the time is up.
pub fn rung(bell: &Doorbell, end: Instant) -> Option<bool> {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut waiting = pin!(bell.rung());
    loop {
        if let Poll::Ready(rung) = waiting.as_mut().poll(&mut context) {
            return Some(rung);
        }
        thread::park_timeout(end.checked_duration_since(Instant::now())?);
    }
}

/// Waits for something that no bell announces.
pub fn eventually(done: impl Fn() -> bool) -> Outcome {
    let end = Instant::now() + PATIENCE;
    while !done() {
        if Instant::now() > end {
            return Err("it never happened".into());
        }
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

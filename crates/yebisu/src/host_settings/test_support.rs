//! Fakes for the reader's tests: a software key, a scripted channel and a
//! connector that counts what it was asked to start.
use super::authority::ReadAuthority;
use super::{
    Error,
    authority::{Owner, Retained, Selection},
    collector::{Channel, Connector, Step},
    service::{Service, Status},
};
use herdr_ssh::{ClientKey, Pins, Route, Target, TunnelExit};
use p256::ecdsa::{Signature, SigningKey, signature::Signer as _};
use sheprd_client::ssh::Resolved;
use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) const HOST: &str = "tester@127.0.0.1:2222";
pub(crate) const PATH: &str = "/home/tester/.config/herdr/config.toml";
pub(crate) const TOML: &[u8] = b"[experimental]\npane_history = true\n";

pub(crate) fn software_key(seed: u8) -> ClientKey {
    let signing = SigningKey::from_slice(&[seed; 32]).unwrap_or_else(|e| panic!("{e}"));
    let public = signing
        .verifying_key()
        .to_sec1_point(false)
        .as_bytes()
        .to_vec();
    ClientKey::new(public, move |message| {
        let signature: Signature = signing.sign(message);
        Ok(signature.to_bytes().into())
    })
    .unwrap_or_else(|e| panic!("{e}"))
}

/// The key seed of `host`'s copy: `HOST` keeps 7, every other host its own,
/// so a copy read under the wrong host shows in its key and target.
pub(crate) fn key_seed(host: &str) -> u8 {
    if host == HOST {
        return 7;
    }
    let sum = host.bytes().fold(0u32, |sum, byte| sum + u32::from(byte));
    u8::try_from(sum % 200).map_or(8, |seed| seed + 8)
}

pub(crate) fn retained(host: &str, credential: u64, trust: u64) -> Retained {
    Retained {
        host: host.to_owned(),
        resolved: direct(
            Target::parse(host).unwrap_or_else(|e| panic!("{e}")),
            Pins::None,
        ),
        key: software_key(key_seed(host)),
        credential_revision: credential,
        trust_revision: trust,
    }
}

/// A direct route to `target` with `pins`, as `resolve` gives a host with
/// no jumps.
pub(crate) fn direct(target: Target, pins: Pins) -> Resolved {
    Resolved {
        route: Route::direct(),
        pin_name: target.pin_name(),
        target,
        pins,
    }
}

pub(crate) fn leaked_owner() -> &'static Owner {
    Box::leak(Box::new(Owner::default()))
}

pub(crate) fn selection(host: &str, path: Option<&str>, approved: bool) -> Selection {
    Selection {
        host: host.to_owned(),
        path: path.map(str::to_owned),
        reader_approved: approved,
    }
}

/// An owner holding a bound authority of generation 5 and a selected file.
pub(crate) fn ready_owner() -> &'static Owner {
    let owner = leaked_owner();
    owner.retain(retained(HOST, 0, 0));
    assert!(owner.bind(HOST, 5));
    owner
        .select(selection(HOST, Some(PATH), true))
        .unwrap_or_else(|e| panic!("{e:?}"));
    owner
}

#[derive(Clone)]
pub(crate) enum Event {
    Data(Vec<u8>),
    Idle,
    Eof,
    Fail,
}

/// Blocks `end()` until released, so a test can change the owner between the
/// end of one read and the dispatch of the next.
#[derive(Default)]
pub(crate) struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub(crate) fn release(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }
    fn wait(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            open = self
                .changed
                .wait(open)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

pub(crate) struct FakeChannel {
    pub(crate) events: VecDeque<Event>,
    /// After the events: `Idle` forever when true, else `Eof`.
    pub(crate) idle_forever: bool,
    pub(crate) exit: Option<TunnelExit>,
    pub(crate) end_complete: bool,
    pub(crate) end_gate: Option<Arc<Gate>>,
    pub(crate) reading: Arc<AtomicBool>,
    pub(crate) wants: Arc<Mutex<Vec<usize>>>,
    pub(crate) input_closed: Arc<AtomicBool>,
    pub(crate) ended: Arc<AtomicUsize>,
}

impl FakeChannel {
    pub(crate) fn exits(status: Option<u32>, body: &[u8]) -> Self {
        let mut events = VecDeque::new();
        for chunk in body.chunks(4096) {
            events.push_back(Event::Data(chunk.to_vec()));
        }
        events.push_back(Event::Eof);
        Self {
            events,
            idle_forever: false,
            exit: Some(TunnelExit::Remote {
                exit_status: status,
                stderr_tail: Vec::new(),
            }),
            end_complete: true,
            end_gate: None,
            reading: Arc::default(),
            wants: Arc::default(),
            input_closed: Arc::default(),
            ended: Arc::default(),
        }
    }
    pub(crate) fn stalled() -> Self {
        let mut channel = Self::exits(Some(0), b"");
        channel.events.clear();
        channel.idle_forever = true;
        channel.exit = None;
        channel
    }
}

impl Channel for FakeChannel {
    fn finish_input(&mut self) -> io::Result<()> {
        self.input_closed.store(true, Ordering::Release);
        Ok(())
    }
    fn read_slice(&mut self, buffer: &mut [u8]) -> io::Result<Step> {
        self.reading.store(true, Ordering::Release);
        self.wants
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(buffer.len());
        match self.events.pop_front() {
            Some(Event::Data(bytes)) => {
                assert!(bytes.len() <= buffer.len(), "reader asked for less");
                buffer[..bytes.len()].copy_from_slice(&bytes);
                Ok(Step::Data(bytes.len()))
            }
            Some(Event::Idle) => {
                std::thread::sleep(Duration::from_millis(5));
                Ok(Step::Idle)
            }
            Some(Event::Fail) => Err(io::Error::other("fake")),
            Some(Event::Eof) => Ok(Step::Eof),
            None if self.idle_forever => {
                std::thread::sleep(Duration::from_millis(5));
                Ok(Step::Idle)
            }
            None => Ok(Step::Eof),
        }
    }
    fn wait_exit(&mut self, slice: Duration) -> Option<TunnelExit> {
        if self.exit.is_none() {
            std::thread::sleep(slice.min(Duration::from_millis(5)));
        }
        self.exit.clone()
    }
    fn end(&mut self) -> bool {
        self.ended.fetch_add(1, Ordering::AcqRel);
        if let Some(gate) = &self.end_gate {
            gate.wait();
        }
        self.end_complete
    }
}

#[derive(Default)]
pub(crate) struct FakeConnector {
    pub(crate) queue: Mutex<VecDeque<FakeChannel>>,
    pub(crate) opens: Arc<AtomicUsize>,
    pub(crate) commands: Arc<Mutex<Vec<String>>>,
}

impl FakeConnector {
    pub(crate) fn with(channels: Vec<FakeChannel>) -> Arc<Self> {
        let connector = Self::default();
        *connector
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = channels.into();
        Arc::new(connector)
    }
    pub(crate) fn opens(&self) -> usize {
        self.opens.load(Ordering::Acquire)
    }
}

impl Connector for FakeConnector {
    fn open(&self, _: &ReadAuthority, command: &str) -> Result<Box<dyn Channel>, Error> {
        self.opens.fetch_add(1, Ordering::AcqRel);
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(command.to_owned());
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .map(|channel| Box::new(channel) as Box<dyn Channel>)
            .ok_or(Error::Transport)
    }
}

pub(crate) fn service(owner: &'static Owner, connector: &Arc<FakeConnector>) -> Service {
    Service::new(owner, connector.clone())
}

/// Polls `service` until `done` holds; fails after five seconds.
pub(crate) fn wait(service: &Service, done: impl Fn(&Status) -> bool) -> Status {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let status = service.status(Instant::now());
        if done(&status) {
            return status;
        }
        assert!(Instant::now() < until, "timed out: {status:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn wait_for(condition: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < until, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

//! The running program: what `yebisu-bell serve` starts, in which order, and how
//! it ends.
//!
//! The record comes first, because it holds the lock that keeps a second
//! program out. The phone-facing server comes last: whoever gets an answer from
//! it finds everything behind it at work. At the end the origin stops first,
//! while the hook clients and the server are still there: an answer that was
//! accepted has to reach its agent, and its device the result.
//!
//! - `home`: the origin and its sources, on every host;
//! - `engine`: that, the hub and the push side;
//! - `satellite`: the program of a host that has its hub elsewhere;
//! - `announce`: from the hub to the push side, and what Apple says back;
//! - `ask_test`: the harmless question of `yebisu-bell ask-test`;
//! - `status`: what the program says about itself.

mod announce;
mod ask_test;
mod engine;
mod home;
mod satellite;
mod status;

pub use announce::{Reach, Refused};
pub use ask_test::{Answered, Told, Trace};
pub(crate) use satellite::Outpost;
pub use status::{DeviceStatus, PushKey, Status, UnreadableServer};

use crate::{
    Error, Result,
    apns::{self, Endpoint, Sender, Timing},
    auth::{self, Rate},
    clock::{SharedClock, SystemClock},
    config::{Config, Identity, Role},
    control::{Halfway, Revoked, Side, Socket},
    descriptors,
    devices::Devices,
    herdr::directory::Directory,
    http::{self, Server},
    hub::Hub,
    link::{Book, Door, JoinCode},
    origin::signs::Signs,
    paths::StateDir,
    random,
    record::{self, RecordHandle, Recovered},
    source::SourceEvent,
};
use announce::Health;
use ask_test::{Asked, Tester};
use engine::{Engine, gone, until};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{sync::mpsc, task::JoinSet, time::timeout};
use yebisu_bell_core::id::{DeviceId, HostId};

/// What the disk holds at the start.
struct Opened {
    state: StateDir,
    config: Config,
    identity: Identity,
    clock: SharedClock,
    record: RecordHandle,
    recovered: Recovered,
    devices: Arc<Devices>,
    book: Arc<Book>,
    key: PushKey,
    sender: Option<Arc<Sender>>,
}

impl Opened {
    /// Blocks on the disk.
    fn open(state: StateDir, config: Config) -> Result<Self> {
        let clock = SystemClock::shared();
        let (record, recovered) = record::open(&state, clock.clone(), random::epoch()?)?;
        let identity = Identity::load_or_create(&state)?;
        let devices = Arc::new(Devices::load_with(state.path(), &recovered.devices)?);
        let book = Arc::new(Book::load(&state, clock.clone())?);
        let (key, sender) = push_key(&state, &config);
        Ok(Self {
            state,
            config,
            identity,
            clock,
            record,
            recovered,
            devices,
            book,
            key,
            sender,
        })
    }
}

/// The way to Apple. Without a usable key the program still runs: the open app
/// works, and `status` says why the closed one hears nothing.
fn push_key(state: &StateDir, config: &Config) -> (PushKey, Option<Arc<Sender>>) {
    match sender(state, config) {
        Ok(Some(sender)) => (PushKey::of(&sender), Some(Arc::new(sender))),
        Ok(None) => (PushKey::Missing, None),
        Err(error) => {
            let reason = error.to_string();
            (PushKey::Unusable { reason }, None)
        }
    }
}

/// The sender for the owner's push key; `None` without `apns/config.json`.
/// Blocks on the disk.
pub(crate) fn sender(state: &StateDir, config: &Config) -> Result<Option<Sender>> {
    let endpoint = match &config.trial {
        Some(trial) => Endpoint::trial(&trial.apns_endpoint)?,
        None => Endpoint::apple(),
    };
    apns::Config::load(state.path())?
        .map(|key| Sender::new(key, endpoint, Timing::default()))
        .transpose()
}

/// As many connections as this program has file `descriptors` for. The limits
/// per address are ones a test runner cannot keep to: all its devices and all
/// its attackers have one address, and they wait for nothing.
fn limits(config: &Config, descriptors: usize) -> http::Limits {
    let real = http::Limits::default();
    let connections = descriptors::for_devices(descriptors, real.connections);
    let real = http::Limits {
        connections,
        connections_per_address: real.connections_per_address.min(connections * 3 / 4),
        ..real
    };
    if config.trial.is_none() {
        return real;
    }
    let plenty = Rate {
        burst: 10_000,
        refill_ms: 1,
    };
    http::Limits {
        auth: auth::Limits {
            claims: plenty,
            challenges: plenty,
            unsigned: plenty,
            ..real.auth
        },
        connections_per_address: real.connections,
        ..real
    }
}

/// What the commands reach through `control.sock`.
pub(crate) struct Program {
    pub(crate) state: StateDir,
    pub(crate) config: Config,
    pub(crate) clock: SharedClock,
    pub(crate) record: RecordHandle,
    pub(crate) devices: Arc<Devices>,
    pub(crate) hub: Hub,
    pub(crate) book: Arc<Book>,
    pub(crate) server: Server,
    door: Door,
    pub(crate) sources: mpsc::Sender<SourceEvent>,
    signs: Arc<Signs>,
    /// The terminal servers of this host.
    terminals: Directory,
    pub(crate) sender: Option<Arc<Sender>>,
    key: PushKey,
    health: Arc<Health>,
    started_ms: u64,
}

impl Program {
    /// Opens a join code for another host.
    pub(crate) fn join_code(&self) -> Result<String> {
        let addresses = self.server.addresses().borrow().to_vec();
        if addresses.is_empty() {
            return Err(auth::Error::NoAddress.into());
        }
        let code = JoinCode {
            token: self.book.open()?,
            fingerprint: self.server.fingerprint(),
            addresses,
        };
        Ok(code.encode())
    }

    /// Whether this hub can only be reached through the local network.
    pub(crate) fn is_only_local(&self) -> bool {
        crate::addresses::only_local(&self.server.addresses().borrow())
    }

    /// Takes a linked host out. Its questions end here at once, and its
    /// connection with them.
    pub(crate) async fn unlink(&self, host: HostId) -> Result<()> {
        let book = Arc::clone(&self.book);
        let removed = blocking(move || book.remove(&host)).await;
        self.hub.detach(&host);
        removed
    }

    /// Ends every right of a device and of its watches.
    pub(crate) async fn revoke(&self, device: &DeviceId) -> Result<Revoked> {
        // Its watches go with it.
        let known = self.devices.list().into_iter();
        let mut gone: Vec<DeviceId> = known
            .filter(|one| one.enrolled_by == Some(*device))
            .map(|one| one.device)
            .collect();
        gone.push(*device);
        let (removal, heard) = tokio::join!(self.server.revoke(device), self.door.heard(&gone));
        let removal = removal?;
        let unfinished = removal.unfinished.map(|why| {
            let open = self.devices.unfinished();
            let mut ours = open
                .iter()
                .filter(|one| removal.devices.contains(&one.device));
            let lasts = ours.all(|one| one.lasts);
            Halfway { lasts, why }
        });
        Ok(Revoked {
            devices: removal.devices,
            unfinished,
            silent: heard.silent,
            away: heard.away,
        })
    }

    fn tester(&self) -> Tester<'_> {
        Tester {
            state: &self.state,
            clock: &self.clock,
            sources: &self.sources,
        }
    }

    pub(crate) async fn ask_test(&self) -> Result<Asked> {
        let opened = ask_test::opened(self.hub.state(), |state| &state.cards);
        self.tester().ask(opened).await
    }

    pub(crate) async fn test_over(&self, asked: Asked) -> Result<Told> {
        let devices = self.devices.list().into_iter();
        let names = devices.map(|device| (device.device, device.name));
        self.tester().over(asked, names.collect(), None).await
    }
}

/// Runs until `stop` ends, or until a part fails without which the program would
/// only look alive. `ready` is called once, when everything works.
pub async fn run(
    state: StateDir,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Result<()> {
    let (state, config) = blocking(move || {
        let config = Config::load(&state)?;
        Ok((state, config))
    })
    .await?;
    let descriptors = descriptors::raise();
    if config.role == Role::Satellite {
        return satellite::run(state, config, stop, ready).await;
    }
    let mut opened = blocking(move || Opened::open(state, config)).await?;
    let record = opened.record.clone();
    let mut engine = Engine::start(&mut opened).await?;
    let mut front = JoinSet::new();
    let limits = limits(&opened.config, descriptors);
    let ended = serve(opened, limits, &mut engine, &mut front, stop, ready).await;
    engine.end().await;
    if let Ok(Some(program)) = &ended {
        program.server.settle().await;
    }
    front.shutdown().await;
    // The very last line. Without it the next run knows that this one crashed.
    let finished = record.finish().await;
    ended.map(drop).and(finished)
}

/// For a part to say why it ended, after another one has ended because of it.
const CAUSE: Duration = Duration::from_millis(200);

/// The error of the first of the ways in that ends by itself.
async fn first_of(front: &mut JoinSet<Error>) -> Error {
    match front.join_next().await {
        Some(Ok(error)) => error,
        Some(Err(_)) | None => Error::Stopped("a part of the program"),
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Error::Stopped("the start"))?
}

/// Opens the ways in, and waits. Returns the program so that its server lives
/// until the engine has ended.
async fn serve(
    opened: Opened,
    limits: http::Limits,
    engine: &mut Engine,
    front: &mut JoinSet<Error>,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Result<Option<Arc<Program>>> {
    let started_ms = opened.clock.wall_ms();
    engine.home.begun().await?;
    let hooks = engine
        .home
        .hooks(&opened.state, &opened.config, opened.clock.clone())
        .await?;
    front.spawn(async move { gone("the hook listener", Ok(hooks.await)) });

    // Before the server: a command that comes as soon as the server answers has
    // to find it. It is served once there is a program to ask.
    let socket = Socket::bind(&opened.state).await?;
    let server = Server::start(http::Options {
        state_dir: opened.state.path().to_owned(),
        listen: opened
            .config
            .listen
            .ok_or(Error::NotFound("listening address"))?,
        hub: engine.hub.clone(),
        devices: opened.devices.clone(),
        record: Arc::new(opened.record.clone()),
        clock: opened.clock.clone(),
        limits,
        extra: engine.door.router(),
    })
    .await?;
    engine.door.open(server.addresses());
    let program = Arc::new(Program {
        state: opened.state,
        config: opened.config,
        clock: opened.clock,
        record: opened.record,
        devices: opened.devices,
        hub: engine.hub.clone(),
        book: opened.book,
        server,
        door: engine.door.clone(),
        sources: engine.home.sources.clone(),
        signs: engine.home.signs.clone(),
        terminals: engine.home.terminals(),
        sender: opened.sender,
        key: opened.key,
        health: engine.health.clone(),
        started_ms,
    });
    ready(&program.status());
    let commands = socket.serve(Side::Hub(program.clone()));
    front.spawn(async move { gone("the control socket", Ok(commands.await)) });

    let failed = async {
        let error = tokio::select! {
            biased;
            error = engine.failed() => return error,
            error = first_of(front) => error,
        };
        // The ways in end when the origin does, and their word hides its own.
        timeout(CAUSE, engine.failed()).await.unwrap_or(error)
    };
    match until(stop, failed).await {
        None => Ok(Some(program)),
        Some(error) => Err(error),
    }
}

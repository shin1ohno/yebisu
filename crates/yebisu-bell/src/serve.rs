//! The running program: what `yebisu-bell serve` starts, in which order, and how
//! it ends.
//!
//! The record comes first, because it holds the lock that keeps a second
//! program out. The phone-facing server comes last: whoever gets an answer from
//! it finds everything behind it at work. At the end the origin stops first,
//! while the hook clients and the server are still there: an answer that was
//! accepted has to reach its agent, and its device the result.
//!
//! - `engine`: the origin, its sources, the hub and the push side;
//! - `announce`: from the hub to the push side, and what Apple says back;
//! - `ask_test`: the harmless question of `yebisu-bell ask-test`;
//! - `status`: what the program says about itself.

mod announce;
mod ask_test;
mod engine;
mod status;

pub use announce::{Reach, Refused};
pub use ask_test::{Answered, Told, Trace};
pub use status::{DeviceStatus, PushKey, Status};

use crate::{
    Error, Result,
    apns::{self, Endpoint, Sender, Timing},
    auth::{self, Rate},
    clock::{SharedClock, SystemClock},
    config::{Config, Identity, Role},
    control::Socket,
    devices::Devices,
    http::{self, Server},
    hub::Hub,
    origin::task::millis,
    paths::StateDir,
    random,
    record::{self, RecordHandle, Recovered},
    source::{
        SourceEvent,
        claude::{Context, Listener},
        claude_adapter::{self, ClaudeAdapter},
    },
};
use announce::Health;
use engine::{Engine, gone, until};
use std::{future::Future, sync::Arc};
use tokio::{sync::mpsc, task::JoinSet};

/// What the disk holds at the start.
struct Opened {
    state: StateDir,
    config: Config,
    identity: Identity,
    clock: SharedClock,
    record: RecordHandle,
    recovered: Recovered,
    devices: Arc<Devices>,
    key: PushKey,
    sender: Option<Arc<Sender>>,
}

impl Opened {
    /// Blocks on the disk.
    fn open(state: StateDir) -> Result<Self> {
        let config = Config::load(&state)?;
        if config.role == Role::Satellite {
            return Err(Error::Unsupported(
                "role = \"satellite\": this version cannot connect to a hub yet",
            ));
        }
        let clock = SystemClock::shared();
        let (record, recovered) = record::open(&state, clock.clone(), random::epoch()?)?;
        let identity = Identity::load_or_create(&state)?;
        let devices = Arc::new(Devices::load(state.path())?);
        let (key, sender) = push_key(&state, &config);
        Ok(Self {
            state,
            config,
            identity,
            clock,
            record,
            recovered,
            devices,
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

/// The limits per address, which a test runner cannot keep to: all its devices
/// and all its attackers have one address, and they wait for nothing.
fn limits(config: &Config) -> http::Limits {
    let real = http::Limits::default();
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
    pub(crate) server: Server,
    pub(crate) sources: mpsc::Sender<SourceEvent>,
    pub(crate) sender: Option<Arc<Sender>>,
    key: PushKey,
    health: Arc<Health>,
    started_ms: u64,
}

/// Runs until `stop` ends, or until a part fails without which the program would
/// only look alive. `ready` is called once, when everything works.
pub async fn run(
    state: StateDir,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Result<()> {
    let mut opened = tokio::task::spawn_blocking(move || Opened::open(state))
        .await
        .map_err(|_| Error::Stopped("the start"))??;
    let record = opened.record.clone();
    let mut engine = Engine::start(&mut opened).await?;
    let mut front = JoinSet::new();
    let ended = serve(opened, &mut engine, &mut front, stop, ready).await;
    engine.end().await;
    if let Ok(Some(program)) = &ended {
        program.server.settle().await;
    }
    front.shutdown().await;
    // The very last line. Without it the next run knows that this one crashed.
    let finished = record.finish().await;
    ended.map(drop).and(finished)
}

/// Opens the ways in, and waits. Returns the program so that its server lives
/// until the engine has ended.
async fn serve(
    opened: Opened,
    engine: &mut Engine,
    front: &mut JoinSet<Error>,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Result<Option<Arc<Program>>> {
    let started_ms = opened.clock.wall_ms();
    let listener = Listener::bind(opened.state.path()).await?;
    let policy = &opened.config.policy;
    let context = Context {
        events: engine.sources.clone(),
        clock: opened.clock.clone(),
        adapter: Arc::new(ClaudeAdapter(policy.clone())),
        locate: claude_adapter::locate(engine.herdr.locator(), engine.herdr.claims()),
        subagents: policy.subagents.into(),
        lifetime_ms: millis(opened.config.lifetime()),
    };
    let hooks = listener.serve(context);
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
        limits: limits(&opened.config),
        extra: axum::Router::new(),
    })
    .await?;
    let program = Arc::new(Program {
        state: opened.state,
        config: opened.config,
        clock: opened.clock,
        record: opened.record,
        devices: opened.devices,
        hub: engine.hub.clone(),
        server,
        sources: engine.sources.clone(),
        sender: opened.sender,
        key: opened.key,
        health: engine.health.clone(),
        started_ms,
    });
    ready(&program.status());
    let commands = socket.serve(program.clone());
    front.spawn(async move { gone("the control socket", Ok(commands.await)) });

    let failed = async {
        tokio::select! {
            error = engine.failed() => error,
            ended = front.join_next() => match ended {
                Some(Ok(error)) => error,
                Some(Err(_)) | None => Error::Stopped("a part of the program"),
            },
        }
    };
    match until(stop, failed).await {
        None => Ok(Some(program)),
        Some(error) => Err(error),
    }
}

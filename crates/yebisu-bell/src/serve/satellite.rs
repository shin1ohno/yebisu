//! The program of a satellite: this host's agents and the link to its hub. It
//! has no devices, no push key and no server of its own.

use super::{
    Asked, Error, PushKey, Result, Status, Tester, Told, ask_test, blocking,
    engine::{finish, gone, until},
    home::{Home, HomeParts},
};
use crate::{
    clock::{SharedClock, SystemClock},
    config::{Config, Identity},
    control::{Side, Socket},
    link::{HubDevice, HubLink, Joined, Link, Local, Membership},
    paths::StateDir,
    random,
    record::{self, RecordHandle, Recovered},
    source::SourceEvent,
};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::{JoinHandle, JoinSet},
};
use yebisu_bell_core::id::DeviceId;

/// For the hub to hear how this host's last questions ended.
const LINK_ENDS: Duration = Duration::from_millis(1_500);

/// What the commands reach through `control.sock` on a satellite.
pub(crate) struct Outpost {
    state: StateDir,
    config: Config,
    identity: Identity,
    clock: SharedClock,
    record: RecordHandle,
    membership: Arc<Membership>,
    sources: mpsc::Sender<SourceEvent>,
    hub: watch::Receiver<HubLink>,
    local: watch::Receiver<Local>,
    started_ms: u64,
}

struct Opened {
    identity: Identity,
    record: RecordHandle,
    recovered: Recovered,
    membership: Arc<Membership>,
}

impl Opened {
    /// Blocks on the disk.
    fn open(state: &StateDir, clock: &SharedClock) -> Result<Self> {
        let (record, mut recovered) = record::open(state, clock.clone(), random::epoch()?)?;
        record.copies().begin(std::mem::take(&mut recovered.lines));
        Ok(Self {
            identity: Identity::load_or_create(state)?,
            record,
            recovered,
            membership: Arc::new(Membership::load(state)?),
        })
    }
}

/// See [`super::run`].
pub(super) async fn run(
    state: StateDir,
    config: Config,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Result<()> {
    let clock = SystemClock::shared();
    let opened = {
        let (state, clock) = (state.clone(), clock.clone());
        blocking(move || Opened::open(&state, &clock)).await?
    };
    let record = opened.record.clone();
    let (mut home, origin, events) = Home::start(HomeParts {
        config: &config,
        identity: &opened.identity,
        clock: clock.clone(),
        record: record.clone(),
        recovered: opened.recovered,
        roster: opened.membership.roster(),
    });
    let (status, hub) = watch::channel(HubLink::default());
    let (shown, local) = watch::channel(Local::default());
    let link = Link {
        name: config.name.clone(),
        identity: opened.identity.clone(),
        clock: clock.clone(),
        membership: opened.membership.clone(),
        record: record.clone(),
        origin,
        events,
        typing: config.typing,
        dial: config.trial.as_ref().and_then(|trial| trial.dial),
        status,
        local: shown,
    };
    let mut linking = tokio::spawn(link.run());
    let outpost = Outpost {
        started_ms: clock.wall_ms(),
        state,
        config,
        identity: opened.identity,
        clock,
        record: opened.record,
        membership: opened.membership,
        sources: home.sources.clone(),
        hub,
        local,
    };
    let mut front = JoinSet::new();
    let ended = serve(outpost, &mut home, &mut linking, &mut front, stop, ready).await;
    // The origin first, while the hook clients are there. Then the link ends by
    // itself, once it has passed on what the origin said last.
    home.end().await;
    finish(&mut linking, LINK_ENDS).await;
    front.shutdown().await;
    let finished = record.finish().await;
    ended.and(finished)
}

async fn serve(
    outpost: Outpost,
    home: &mut Home,
    linking: &mut JoinHandle<()>,
    front: &mut JoinSet<Error>,
    stop: impl Future<Output = ()>,
    ready: impl FnOnce(&Status),
) -> Result<()> {
    let hooks = home
        .hooks(&outpost.state, &outpost.config, outpost.clock.clone())
        .await?;
    front.spawn(async move { gone("the hook listener", Ok(hooks.await)) });
    let socket = Socket::bind(&outpost.state).await?;
    ready(&outpost.status());
    let commands = socket.serve(Side::Satellite(Arc::new(outpost)));
    front.spawn(async move { gone("the control socket", Ok(commands.await)) });
    let failed = async {
        tokio::select! {
            ended = &mut home.deciding => gone("the origin", ended),
            _ = linking => Error::Stopped("the link to the hub"),
            ended = front.join_next() => match ended {
                Some(Ok(error)) => error,
                Some(Err(_)) | None => Error::Stopped("a part of the program"),
            },
        }
    };
    until(stop, failed).await.map_or(Ok(()), Err)
}

impl Outpost {
    pub(crate) fn status(&self) -> Status {
        let devices = |wanted: fn(&HubDevice) -> bool| {
            let mut devices = self.devices();
            devices.retain(wanted);
            devices
        };
        Status {
            v: 1,
            running: true,
            version: self.config.version(),
            name: self.config.name.clone(),
            host: self.identity.host(),
            trial: self.config.trial.is_some(),
            started_ms: self.started_ms,
            now_ms: self.clock.wall_ms(),
            addresses: Vec::new(),
            without_effect: super::status::without_effect(&self.config),
            record_failing: self.record.failing(),
            push_key: PushKey::AtHub,
            push_refused: None,
            devices: Vec::new(),
            open: self.local.borrow().cards.len(),
            agents: self.local.borrow().agents,
            links: Vec::new(),
            unaccepted: devices(|device| !device.accepted),
            to_check: devices(|device| device.by_revoked),
            hub: Some(self.hub.borrow().clone()),
        }
    }

    pub(crate) fn devices(&self) -> Vec<HubDevice> {
        self.membership.devices()
    }

    /// The owner says that a device of the hub may answer for this host.
    pub(crate) async fn accept(&self, device: DeviceId, check: String) -> Result<()> {
        let membership = Arc::clone(&self.membership);
        let accepted = blocking(move || membership.accept(&device, &check)).await?;
        self.record.append(accepted.line()).await
    }

    pub(crate) async fn join(&self, code: &str) -> Result<(Joined, Vec<HubDevice>)> {
        let name = &self.config.name;
        self.membership
            .join(&self.identity, name, code, &*self.clock)
            .await
    }

    pub(crate) async fn leave(&self) -> Result<()> {
        let membership = Arc::clone(&self.membership);
        blocking(move || membership.leave()).await
    }

    fn tester(&self) -> Tester<'_> {
        Tester {
            state: &self.state,
            clock: &self.clock,
            sources: &self.sources,
        }
    }

    pub(crate) async fn ask_test(&self) -> Result<Asked> {
        if !matches!(*self.hub.borrow(), HubLink::Connected { .. }) {
            return Err(Error::HostUnreachable);
        }
        let opened = ask_test::opened(self.local.clone(), |local| &local.cards);
        self.tester().ask(opened).await
    }

    pub(crate) async fn test_over(&self, asked: Asked) -> Result<Told> {
        let devices = self.devices().into_iter();
        let names = devices.map(|device| (device.device, device.name));
        let hub = self.membership.current().map(|joined| joined.hub_name);
        self.tester().over(asked, names.collect(), hub).await
    }
}

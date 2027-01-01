//! What works whether or not anybody can reach this host: the origin, its
//! sources, the hub and the push side. Each part has one way to end, and
//! [`Engine::end`] lets each finish what it has begun.

use super::{
    Opened,
    announce::{self, Health},
    home::{Home, HomeParts},
};
use crate::{
    Error, Result,
    clock::SharedClock,
    hub::{Hub, SharedRecord},
    link::{Door, DoorParts},
    push::{self, Notices, Pace},
    source::Acts,
};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{
    sync::oneshot,
    task::{JoinError, JoinHandle},
    time::timeout,
};
use yebisu_bell_core::fleet::Host;

/// For the news of the end to pass through the hub, and meanwhile for the
/// devices whose answers were decided last to read the reply.
const HUB_ENDS: Duration = Duration::from_millis(300);
/// For the last notices to reach Apple. What needs a second attempt then stays
/// unsaid; the opened app corrects it.
const PUSHES_END: Duration = Duration::from_millis(1_200);

pub(super) struct Engine {
    pub(super) hub: Hub,
    pub(super) home: Home,
    /// For the hosts that join this hub.
    pub(super) door: Door,
    pub(super) health: Arc<Health>,
    pub(super) acts: Acts,
    end_news: oneshot::Sender<()>,
    announcing: JoinHandle<Result<()>>,
    pushing: JoinHandle<()>,
}

impl Engine {
    pub(super) async fn start(opened: &mut Opened) -> Result<Self> {
        let host = opened.identity.host();
        let clock: SharedClock = opened.clock.clone();
        let mut recovered = std::mem::take(&mut opened.recovered);
        let record: SharedRecord = Arc::new(opened.record.clone());
        let roster = opened.devices.roster();
        let (hub, news) = Hub::new(host, roster.clone(), record, clock.clone());
        // What the devices were told before must hold after a restart too, so
        // the hub hears it before anybody can ask.
        let decided = recovered.decided.iter();
        hub.remember_answers(
            decided.map(|press| (press.device, press.request, press.content, press.outcome)),
        );
        hub.remember_undecided(std::mem::take(&mut recovered.undecided));
        let receipts = recovered.receipts.iter().copied();
        hub.remember_receipts(receipts).await;

        let door = Door::new(DoorParts {
            name: opened.config.name.clone(),
            hub: hub.clone(),
            devices: opened.devices.clone(),
            book: opened.book.clone(),
            record: Arc::new(opened.record.for_others()),
            copied: std::mem::take(&mut recovered.copied),
            clock: clock.clone(),
        });

        let running = push::start(
            opened.sender.clone(),
            opened.record.clone(),
            Notices { hub: host },
            clock.clone(),
            opened.devices.push_devices(),
            Pace::default(),
        );
        let health = Arc::new(Health::default());
        let heard = announce::listen(running.news, health.clone(), clock.clone());
        tokio::spawn(heard);
        let (end_news, news_end) = oneshot::channel();
        let announced = announce::announce(news, hub.state(), running.pushes, news_end);
        let announcing = tokio::spawn(announced);

        let (home, origin, events) = Home::start(HomeParts {
            state: &opened.state,
            config: &opened.config,
            name: tokio::sync::watch::channel(opened.config.name.clone()).1,
            identity: &opened.identity,
            clock,
            record: opened.record.clone(),
            recovered,
            roster,
        });
        let acts = origin.acts().clone();
        hub.attach(origin, events)?;
        Ok(Self {
            hub,
            home,
            door,
            health,
            acts,
            end_news,
            announcing,
            pushing: running.task,
        })
    }

    /// Ends with the error of the first part that stops by itself.
    pub(super) async fn failed(&mut self) -> Error {
        tokio::select! {
            ended = &mut self.home.deciding => gone("the origin", ended),
            ended = &mut self.announcing => gone("the announcer", ended),
            _ = &mut self.pushing => Error::Stopped("the push planner"),
        }
    }

    /// Withdraws this host's questions and tells the devices. Those of linked
    /// hosts stay: they are still open, and the next run hears of them again.
    pub(super) async fn end(mut self) {
        self.home.end().await;
        let mut hosts = self.hub.state();
        let here = self.hub.host();
        let ended = |host: &Host| host.host != here || !host.reachable;
        let gone = hosts.wait_for(|state| state.hosts.iter().all(ended));
        let _ = timeout(HUB_ENDS, gone).await;
        let _ = self.end_news.send(());
        finish(&mut self.announcing, HUB_ENDS).await;
        finish(&mut self.pushing, PUSHES_END).await;
    }
}

/// A finished task must not be polled again.
pub(super) async fn finish<T>(task: &mut JoinHandle<T>, limit: Duration) {
    if !task.is_finished() && timeout(limit, &mut *task).await.is_err() {
        task.abort();
    }
}

/// Why a task that should run for ever is over.
pub(super) fn gone(what: &'static str, ended: Result<Result<()>, JoinError>) -> Error {
    match ended {
        Ok(Err(error)) => error,
        Ok(Ok(())) | Err(_) => Error::Stopped(what),
    }
}

/// `work`, unless `stop` comes first.
pub(super) async fn until<T>(
    stop: impl Future<Output = ()>,
    work: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        () = stop => None,
        done = work => Some(done),
    }
}

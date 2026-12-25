//! What works whether or not anybody can reach this host: the origin, its
//! sources, the hub and the push side. Each part has one way to end, and
//! [`Engine::end`] lets each finish what it has begun.

use super::{
    Opened,
    announce::{self, Health},
};
use crate::{
    Error, HostTerminals, Result,
    clock::SharedClock,
    hub::{Hub, SharedRecord},
    origin::{self, task::OriginParts},
    push::{self, Notices, Pace},
    source::{
        SourceEvent, codex,
        herdr::{HerdrSource, Settings},
    },
};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::{JoinError, JoinHandle, JoinSet},
    time::timeout,
};

/// For the owner task to end: longer than it waits for hand-overs itself.
const ORIGIN_ENDS: Duration = Duration::from_millis(2_500);
/// For the news of the end to pass through the hub, and meanwhile for the
/// devices whose answers were decided last to read the reply.
const HUB_ENDS: Duration = Duration::from_millis(300);
/// For the last notices to reach Apple. What needs a second attempt then stays
/// unsaid; the opened app corrects it.
const PUSHES_END: Duration = Duration::from_millis(1_200);

pub(super) struct Engine {
    pub(super) hub: Hub,
    pub(super) sources: mpsc::Sender<SourceEvent>,
    pub(super) herdr: HerdrSource,
    pub(super) health: Arc<Health>,
    end_origin: watch::Sender<bool>,
    deciding: JoinHandle<Result<()>>,
    end_news: oneshot::Sender<()>,
    announcing: JoinHandle<Result<()>>,
    pushing: JoinHandle<()>,
    /// Ends when this is dropped, after the origin: an answer that was accepted
    /// is still written.
    _codex: JoinSet<()>,
}

impl Engine {
    pub(super) async fn start(opened: &mut Opened) -> Result<Self> {
        let host = opened.identity.host();
        let clock: SharedClock = opened.clock.clone();
        let recovered = std::mem::take(&mut opened.recovered);
        let record: SharedRecord = Arc::new(opened.record.clone());
        let roster = opened.devices.roster();
        let (hub, news) = Hub::new(host, roster.clone(), record, clock.clone());
        // What the devices were told before must hold after a restart too, so
        // the hub hears it before anybody can ask.
        let decided = recovered.decided.iter();
        hub.remember_answers(
            decided.map(|press| (press.device, press.request, press.content, press.outcome)),
        );
        let receipts = recovered.receipts.iter().copied();
        hub.remember_receipts(receipts).await;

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

        let (sources, source_events) = mpsc::channel(origin::task::SOURCE_EVENTS);
        let settings = Settings {
            lifetime: opened.config.lifetime(),
            ..Settings::default()
        };
        let herdr = HerdrSource::start(settings, clock.clone(), sources.clone());
        let mut following = JoinSet::new();
        if let Some(home) = codex::home_of(|name| std::env::var_os(name)) {
            let parts = codex::Parts {
                events: sources.clone(),
                clock: clock.clone(),
                policy: opened.config.policy.clone(),
                directory: herdr.directory(),
                claims: herdr.claims(),
                lifetime_ms: origin::task::millis(opened.config.lifetime()),
            };
            let context = codex::Context::new(home, codex::of_this_host(), parts);
            following.spawn(codex::run(context));
        }
        let (end_origin, stop) = watch::channel(false);
        let parts = OriginParts {
            host,
            name: opened.config.name.clone(),
            version: opened.config.version(),
            clock,
            record: opened.record.clone(),
            recovered,
            roster,
            lifetime: opened.config.lifetime(),
            hold: Duration::from_secs(opened.config.policy.present_delay_seconds.into()),
            stop,
            limits: origin::task::Limits::default(),
        };
        let terminals = Arc::new(HostTerminals(herdr.terminals()));
        let (origin, events, deciding) = origin::task::spawn(parts, source_events, terminals);
        hub.attach(origin, events)?;
        Ok(Self {
            hub,
            sources,
            herdr,
            health,
            end_origin,
            deciding,
            end_news,
            announcing,
            pushing: running.task,
            _codex: following,
        })
    }

    /// Ends with the error of the first part that stops by itself.
    pub(super) async fn failed(&mut self) -> Error {
        tokio::select! {
            ended = &mut self.deciding => gone("the origin", ended),
            ended = &mut self.announcing => gone("the announcer", ended),
            _ = &mut self.pushing => Error::Stopped("the push planner"),
        }
    }

    /// Withdraws what is open and tells the devices. An answer that was already
    /// accepted still reaches its agent, as long as its source goes on.
    pub(super) async fn end(mut self) {
        let _ = self.end_origin.send(true);
        finish(&mut self.deciding, ORIGIN_ENDS).await;
        let mut hosts = self.hub.state();
        let gone = hosts.wait_for(|state| state.hosts.iter().all(|host| !host.reachable));
        let _ = timeout(HUB_ENDS, gone).await;
        let _ = self.end_news.send(());
        finish(&mut self.announcing, HUB_ENDS).await;
        finish(&mut self.pushing, PUSHES_END).await;
    }
}

/// A finished task must not be polled again.
async fn finish<T>(task: &mut JoinHandle<T>, limit: Duration) {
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

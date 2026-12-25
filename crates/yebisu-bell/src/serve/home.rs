//! This host's own agents, the same on a hub and on a satellite: the origin and
//! its sources.

use crate::{
    HostTerminals, Result,
    clock::SharedClock,
    config::{Config, Identity},
    herdr::directory::Directory,
    origin::{
        self, OriginEvent, OriginHandle, Roster,
        signs::Signs,
        task::{OriginParts, millis},
    },
    paths::StateDir,
    record::{RecordHandle, Recovered},
    source::{
        SourceEvent,
        claude::{Context, Listener},
        claude_adapter::{self, ClaudeAdapter},
        codex,
        herdr::{HerdrSource, Settings},
    },
};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::{JoinHandle, JoinSet},
};

/// For the owner task to end: longer than it waits for hand-overs itself.
const ORIGIN_ENDS: Duration = Duration::from_millis(2_500);

pub(super) struct Home {
    pub(super) sources: mpsc::Sender<SourceEvent>,
    herdr: HerdrSource,
    end: watch::Sender<bool>,
    pub(super) deciding: JoinHandle<Result<()>>,
    /// What the origin tells of itself.
    pub(super) signs: Arc<Signs>,
    /// The Codex client, which ends with this value.
    _codex: JoinSet<()>,
}

pub(super) struct HomeParts<'a> {
    pub(super) state: &'a StateDir,
    pub(super) config: &'a Config,
    /// What this host is called on its cards.
    pub(super) name: watch::Receiver<String>,
    pub(super) identity: &'a Identity,
    pub(super) clock: SharedClock,
    pub(super) record: RecordHandle,
    pub(super) recovered: Recovered,
    /// The devices whose answers count here.
    pub(super) roster: Roster,
}

impl Home {
    /// Starts the origin. Its events are for the hub, wherever that is.
    pub(super) fn start(parts: HomeParts<'_>) -> (Self, OriginHandle, mpsc::Receiver<OriginEvent>) {
        let (state, config, clock) = (parts.state, parts.config, parts.clock);
        let (sources, source_events) = mpsc::channel(origin::task::SOURCE_EVENTS);
        let settings = Settings {
            lifetime: config.lifetime(),
            ..Settings::default()
        };
        let herdr = HerdrSource::start(settings, clock.clone(), sources.clone());
        let mut following = JoinSet::new();
        if let Some(home) = codex::home_of(|name| std::env::var_os(name)) {
            let parts = codex::Parts {
                events: sources.clone(),
                clock: clock.clone(),
                policy: config.policy.clone(),
                directory: herdr.directory(),
                claims: herdr.claims(),
                state: Some(state.clone()),
                lifetime_ms: millis(config.lifetime()),
            };
            let context = codex::Context::new(home, codex::of_this_host(), parts);
            following.spawn(codex::run(context));
        }
        let (end, stop) = watch::channel(false);
        let signs = Arc::new(Signs::default());
        let origin = OriginParts {
            host: parts.identity.host(),
            name: parts.name,
            version: config.version(),
            clock,
            record: parts.record,
            recovered: parts.recovered,
            roster: parts.roster,
            lifetime: config.lifetime(),
            hold: Duration::from_secs(config.policy.present_delay_seconds.into()),
            stop,
            signs: Arc::clone(&signs),
            limits: origin::task::Limits::default(),
        };
        let terminals = Arc::new(HostTerminals(herdr.terminals()));
        let (handle, events, deciding) = origin::task::spawn(origin, source_events, terminals);
        let home = Self {
            sources,
            herdr,
            end,
            deciding,
            signs,
            _codex: following,
        };
        (home, handle, events)
    }

    /// What is known of the terminal servers.
    pub(super) fn terminals(&self) -> Directory {
        self.herdr.directory()
    }

    /// Waits until the origin has written its first lines. Before that nothing
    /// here works, and with a disk that is full it ends with that error.
    pub(super) async fn begun(&mut self) -> Result<()> {
        tokio::select! {
            biased;
            () = self.signs.begun() => Ok(()),
            ended = &mut self.deciding => Err(super::engine::gone("the origin", ended)),
        }
    }

    /// Lets Claude Code's hooks in.
    pub(super) async fn hooks(
        &self,
        state: &StateDir,
        config: &Config,
        clock: SharedClock,
    ) -> Result<impl Future<Output = Result<()>> + Send + use<>> {
        let listener = Listener::bind(state.path()).await?;
        let policy = &config.policy;
        Ok(listener.serve(Context {
            events: self.sources.clone(),
            clock,
            adapter: Arc::new(ClaudeAdapter(policy.clone())),
            locate: claude_adapter::locate(self.herdr.locator(), self.herdr.claims()),
            subagents: policy.subagents.into(),
            lifetime_ms: millis(config.lifetime()),
        }))
    }

    /// Withdraws what is open. An answer that was already accepted still
    /// reaches its agent, as long as its source goes on.
    pub(super) async fn end(&mut self) {
        let _ = self.end.send(true);
        super::engine::finish(&mut self.deciding, ORIGIN_ENDS).await;
    }
}

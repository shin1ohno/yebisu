//! Codex in the terminals of Herdr. Its own source asks for what the shared
//! server knows, and the Herdr source for the rest, such as a form of an MCP
//! server. Neither may silence the other about a terminal that is not its.
#![allow(clippy::unwrap_used, clippy::panic)]

#[allow(dead_code)]
mod codex_support;
#[allow(dead_code)]
mod support;

use codex_support::{THREAD, listen, meet, seat};
use serde_json::json;
use std::{path::PathBuf, sync::Arc, time::Duration};
use support::{Events, Folder, herdr1::Herdr1, settings, start};
use tokio::{sync::mpsc, time::sleep};
use yebisu_bell::{
    clock::SystemClock,
    source::{AgentKey, SourceEvent, codex, herdr::HerdrSource},
};
use yebisu_bell_core::policy::Policy;

/// Longer than the Herdr source takes to tell that an agent waits.
const TOLD: Duration = Duration::from_millis(1_200);
/// By now a prompt on a screen is another one than the question's.
const LATER: Duration = Duration::from_secs(3);

/// Codex programs in one folder, some of them in a Herdr of their own each.
struct Host {
    _folder: Folder,
    _source: HerdrSource,
    work: PathBuf,
    panes: Vec<Herdr1>,
    seen: Events,
    told: mpsc::Receiver<SourceEvent>,
    kept: Vec<SourceEvent>,
    server: codex_support::Server,
    codex: tokio::task::JoinHandle<()>,
}

impl Host {
    async fn new(panes: usize, programs: u32) -> Self {
        let folder = Folder::new();
        let work = folder.0.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let work = work.canonicalize().unwrap();
        // Two sessions, because one fake Herdr has one pane.
        let places = ["herdr", "herdr/sessions/side"].iter().take(panes);
        let started = places.map(|place| {
            let herdr = Herdr1::start(&folder.0.join(place));
            herdr.state().other = Some(("codex", work.clone()));
            herdr
        });
        let panes = started.collect();
        let (source, mut seen) = start(settings(&folder.0));
        seen.during(Duration::from_millis(700)).await;

        let (sender, told) = mpsc::channel(64);
        let seats: Vec<_> = (1..=programs).map(|pid| seat(pid, &work)).collect();
        let parts = codex::Parts {
            events: sender,
            clock: SystemClock::shared(),
            policy: Policy::default(),
            directory: source.directory(),
            claims: source.claims(),
            state: None,
            lifetime_ms: 86_400_000,
        };
        let look: codex::Look = Arc::new(move || {
            let now = seats.clone();
            Box::pin(async move { Some(now) })
        });
        let listener = listen(&folder.0);
        let context = codex::Context::new(folder.0.clone(), look, parts);
        let codex = tokio::spawn(codex::run(context));
        let mut server = meet(&listener).await;
        let list = server.call("thread/loaded/list").await;
        server.reply(&list, json!({ "data": [] })).await;
        server.started(None).await;
        Self {
            _folder: folder,
            _source: source,
            work,
            panes,
            seen,
            told,
            kept: Vec::new(),
            server,
            codex,
        }
    }

    /// `THREAD` begins to wait, and its request `id` is told.
    async fn asks(&mut self, id: u32) {
        self.server.waits(true).await;
        if id == 0 {
            let resume = self.server.call("thread/resume").await;
            let thread = json!({ "cwd": self.work, "thread": { "id": THREAD } });
            self.server.reply(&resume, thread).await;
        }
        self.server.command(json!(id), "a").await;
        // A question whose event is dropped is given up.
        while !matches!(self.kept.last(), Some(SourceEvent::Asked { .. })) {
            self.kept.push(self.told.recv().await.unwrap());
        }
        self.kept.push(self.told.recv().await.unwrap());
    }

    /// The Herdr servers whose agent the Herdr source asks for in this time.
    async fn asked_by_herdr(&mut self, time: Duration) -> Vec<String> {
        let events = self.seen.during(time).await.into_iter();
        let asked = events.filter_map(|event| match event {
            SourceEvent::Asked {
                agent: Some(AgentKey::Herdr { session, .. }),
                ..
            } => Some(session),
            SourceEvent::Asked { .. } => panic!("no agent"),
            _ => None,
        });
        asked.collect()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.codex.abort();
    }
}

#[tokio::test]
async fn a_question_in_a_plain_terminal_does_not_silence_a_pane() {
    let mut host = Host::new(1, 2).await;
    host.asks(0).await;
    sleep(LATER).await;
    host.panes[0].go("blocked");
    assert_eq!(host.asked_by_herdr(TOLD).await.len(), 1);
}

#[tokio::test]
async fn a_question_stands_for_one_pane_and_not_for_its_neighbour() {
    let mut host = Host::new(2, 2).await;
    host.asks(0).await;
    // The screen shows it a moment later.
    host.panes[0].go("blocked");
    assert!(host.asked_by_herdr(TOLD).await.is_empty());
    sleep(LATER).await;
    host.panes[1].go("blocked");
    assert_eq!(host.asked_by_herdr(TOLD).await.len(), 1);
    // It is answered at the terminal and the next one comes, which Herdr cannot
    // tell from the one before.
    host.server.resolved(json!(0)).await;
    host.asks(1).await;
    assert!(host.asked_by_herdr(TOLD).await.is_empty());
    // The pane goes on and then shows something else, while the question is
    // still open: it was never the question's.
    host.panes[0].go("working");
    sleep(LATER).await;
    host.panes[0].go("blocked");
    assert_eq!(host.asked_by_herdr(TOLD).await.len(), 1);
}

#[tokio::test]
async fn the_only_codex_of_a_folder_is_asked_for_once() {
    let mut host = Host::new(1, 1).await;
    host.asks(0).await;
    sleep(LATER).await;
    host.panes[0].go("blocked");
    assert!(host.asked_by_herdr(TOLD).await.is_empty());
}

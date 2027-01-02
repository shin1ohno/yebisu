//! A whole origin with a real record on disk, a clock the test moves, devices
//! that sign, and sources the test plays itself.
#![allow(dead_code)]

use p256::ecdsa::SigningKey;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
};
use yebisu_bell::{
    Error, Result,
    clock::Clock,
    origin::{
        Changes, Input, OriginEvent, OriginHandle, Roster, Screen,
        signs::Signs,
        task::{Limits, OriginParts, SOURCE_EVENTS, spawn},
        terminal::{Pending, Place, Terminals},
    },
    paths::StateDir,
    random,
    record::{self, Append, Item, RecordHandle, Recovered},
    source::{AgentKey, Channel, Episode, HandOff, Right, SourceEvent, SourceName},
};
use yebisu_bell_core::{
    answer::{Answer, PartAnswer},
    ask::Ask,
    card::{Card, Choice, Effect, Kind, Part, Reply},
    desk::{Closed, HandOver, Outcome},
    id::{DeviceId, HostId, QuestionId, RequestId},
    record::{Event, Line},
    trust::{DeviceKeys, Level, PublicKey, sign},
};

pub const HOUR: u64 = 60 * 60 * 1_000;
pub const WALL: u64 = 1_798_104_297_000;
pub const HOST: HostId = HostId::from_bytes([7; 32]);

/// A private directory that disappears with the test.
pub struct Temp(PathBuf);

impl Temp {
    pub fn new() -> Self {
        let mark = u64::from_be_bytes(random::bytes().unwrap());
        Self(std::env::temp_dir().join(format!("yebisu-bell-test-{mark:016x}")))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn state(&self) -> StateDir {
        StateDir::open(&self.0).unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct FakeClock {
    wall: AtomicU64,
    mono: AtomicU64,
}

impl FakeClock {
    pub fn at(wall: u64) -> Arc<Self> {
        Arc::new(Self {
            wall: AtomicU64::new(wall),
            mono: AtomicU64::new(1_000),
        })
    }

    pub fn advance(&self, ms: u64) {
        self.wall.fetch_add(ms, Ordering::SeqCst);
        self.mono.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn now(&self) -> u64 {
        self.wall.load(Ordering::SeqCst)
    }

    pub fn mono(&self) -> u64 {
        self.mono.load(Ordering::SeqCst)
    }

    pub fn set_wall(&self, wall: u64) {
        self.wall.store(wall, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn wall_ms(&self) -> u64 {
        self.wall.load(Ordering::SeqCst)
    }

    fn mono_ms(&self) -> u64 {
        self.mono.load(Ordering::SeqCst)
    }
}

/// The two paired devices of every rig. Computing public keys is slow without
/// optimisation, and 1,000 schedules need the same ones.
static PAIRED: LazyLock<[(Device, DeviceKeys); 2]> = LazyLock::new(|| {
    [1, 2].map(|seed| {
        let device = Device::new(seed);
        let keys = device.keys();
        (device, keys)
    })
});

/// A paired phone.
#[derive(Clone)]
pub struct Device {
    pub id: DeviceId,
    everyday: SigningKey,
    presence: SigningKey,
}

impl Device {
    pub fn new(seed: u8) -> Self {
        Self {
            id: DeviceId::from_bytes([seed; 16]),
            everyday: SigningKey::from_slice(&[seed; 32]).unwrap(),
            presence: SigningKey::from_slice(&[seed + 100; 32]).unwrap(),
        }
    }

    pub fn keys(&self) -> DeviceKeys {
        let public = |key: &SigningKey| {
            let point = key.verifying_key().to_sec1_point(false);
            PublicKey::from_point(point.as_bytes()).unwrap()
        };
        DeviceKeys {
            everyday: public(&self.everyday),
            presence: Some(public(&self.presence)),
        }
    }

    /// Signs `choice` of the first part, as a press on a fresh notice does.
    pub fn press(&self, card: &Card, choice: &str) -> Answer {
        self.press_as(card, choice, Level::Unlocked, fresh_request())
    }

    pub fn press_as(&self, card: &Card, choice: &str, level: Level, request: RequestId) -> Answer {
        self.signed(self.unsigned(card, choice, level, request))
    }

    pub fn unsigned(&self, card: &Card, choice: &str, level: Level, request: RequestId) -> Answer {
        Answer {
            v: 1,
            device: self.id,
            level,
            question: card.question,
            host: card.host,
            digest: card.digest,
            answers: vec![PartAnswer {
                choices: vec![choice.to_owned()],
                text: None,
            }],
            reply: None,
            request,
            sent_ms: WALL,
            surface: "watch".to_owned(),
            signature: String::new(),
        }
    }

    pub fn signed(&self, mut answer: Answer) -> Answer {
        let key = match answer.level {
            Level::Presence => &self.presence,
            Level::Locked | Level::Unlocked => &self.everyday,
        };
        answer.signature = sign(key, &answer.signed_bytes());
        answer
    }
}

pub fn fresh_request() -> RequestId {
    RequestId::from_bytes(random::bytes().unwrap())
}

pub fn choice(id: &str, label: &str, effect: Effect, need: Level) -> Choice {
    Choice {
        id: id.to_owned(),
        label: label.to_owned(),
        effect,
        need,
    }
}

/// Permission for one command: `c1` allows, `c2` denies.
pub fn approval(command: &str) -> Ask {
    Ask {
        agent: "claude".to_owned(),
        place: "yebisu".to_owned(),
        kind: Kind::Approval,
        title: "Bash".to_owned(),
        body: command.to_owned(),
        parts: vec![Part {
            header: String::new(),
            text: "Allow this command?".to_owned(),
            multi: false,
            custom: false,
            choices: vec![
                choice("c1", "Allow once", Effect::Allow, Level::Unlocked),
                choice("c2", "Deny", Effect::Deny, Level::Locked),
            ],
        }],
        reply: Reply::Unlocked,
        evidence: command.to_owned(),
    }
}

pub fn pane(name: &str) -> AgentKey {
    AgentKey::Herdr {
        session: "main".to_owned(),
        boot: "b1".to_owned(),
        pane: name.to_owned(),
    }
}

/// Terminals that answer at once and remember what was typed.
#[derive(Default)]
pub struct FakeTerminals {
    pub typed: std::sync::Mutex<Vec<(AgentKey, Input)>>,
    pub asked: std::sync::Mutex<Vec<Place>>,
    /// Requests for this session name never end.
    pub stuck: Option<String>,
}

impl FakeTerminals {
    fn is_stuck(&self, agent: &AgentKey) -> bool {
        matches!(agent, AgentKey::Herdr { pane, .. } if Some(pane) == self.stuck.as_ref())
    }
}

impl Terminals for FakeTerminals {
    fn screen(&self, agent: AgentKey, since: Option<u64>, _: Duration) -> Pending<'_, Screen> {
        Box::pin(async move {
            if self.is_stuck(&agent) {
                std::future::pending::<()>().await;
            }
            Ok(Screen {
                rev: since.unwrap_or(0) + 1,
                columns: 80,
                rows: Vec::new(),
                cut: false,
            })
        })
    }

    fn input(&self, agent: AgentKey, input: Input, _: Right) -> Pending<'_, ()> {
        Box::pin(async move {
            tokio::task::yield_now().await;
            self.typed.lock().unwrap().push((agent, input));
            Ok(())
        })
    }

    fn changes(&self, place: Place) -> Pending<'_, Changes> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(place);
            Ok(Changes {
                base: "main".to_owned(),
                ..Changes::default()
            })
        })
    }
}

/// A running origin and everything around it.
pub struct Rig {
    pub temp: Temp,
    pub clock: Arc<FakeClock>,
    pub origin: OriginHandle,
    pub events: mpsc::Receiver<OriginEvent>,
    pub sources: mpsc::Sender<SourceEvent>,
    pub roster: watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>,
    pub stop: watch::Sender<bool>,
    pub task: JoinHandle<Result<()>>,
    pub terminals: Arc<FakeTerminals>,
    pub phone: Device,
    pub watch: Device,
    next_episode: u64,
}

pub struct Setup {
    pub temp: Temp,
    pub clock: Arc<FakeClock>,
    pub signs: Arc<Signs>,
    pub limits: Limits,
    pub terminals: FakeTerminals,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            temp: Temp::new(),
            clock: FakeClock::at(WALL),
            signs: Arc::default(),
            limits: Limits::default(),
            terminals: FakeTerminals::default(),
        }
    }
}

impl Setup {
    pub fn start(self) -> Rig {
        let state = self.temp.state();
        let epoch = random::epoch().unwrap();
        let (record, recovered) = record::open(&state, self.clock.clone(), epoch).unwrap();
        self.start_with(record, recovered)
    }

    /// With a disk that the test plays.
    pub fn start_on(self) -> (Rig, mpsc::Receiver<Append>) {
        let (record, appends) = RecordHandle::new(random::epoch().unwrap());
        (self.start_with(record, Recovered::default()), appends)
    }

    fn start_with(self, record: RecordHandle, recovered: Recovered) -> Rig {
        let known = PAIRED
            .iter()
            .map(|(device, keys)| (device.id, keys.clone()))
            .collect();
        let [phone, watch] = PAIRED.each_ref().map(|(device, _)| device.clone());
        let (roster, roster_now): (_, Roster) = watch::channel(Arc::new(known));
        let (stop, stop_now) = watch::channel(false);
        let (sources, source_events) = mpsc::channel(SOURCE_EVENTS);
        let terminals = Arc::new(self.terminals);
        let parts = OriginParts {
            host: HOST,
            name: watch::channel("pro-dev".to_owned()).1,
            version: "0.0.0-test".to_owned(),
            clock: self.clock.clone(),
            record,
            recovered,
            roster: roster_now,
            lifetime: Duration::from_secs(24 * 60 * 60),
            hold: Duration::from_secs(20),
            stop: stop_now,
            signs: Arc::clone(&self.signs),
            limits: self.limits,
        };
        let (origin, events, task) = spawn(parts, source_events, terminals.clone());
        Rig {
            temp: self.temp,
            clock: self.clock,
            origin,
            events,
            sources,
            roster,
            stop,
            task,
            terminals,
            phone,
            watch,
            next_episode: 0,
        }
    }
}

/// Starts again in the directory of a run that ended, once its writer has
/// written what it had and let go of the record.
pub async fn restart(temp: Temp, clock: Arc<FakeClock>) -> Rig {
    let lock = std::fs::File::open(temp.path().join("record/lock")).unwrap();
    while lock.try_lock().is_err() {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    drop(lock);
    Setup {
        temp,
        clock,
        ..Setup::default()
    }
    .start()
}

/// One question as its source holds it.
pub struct Question {
    pub card: Card,
    pub episode: Episode,
    pub answer: oneshot::Receiver<HandOff>,
}

impl Rig {
    pub fn start() -> Self {
        Setup::default().start()
    }

    /// The next event of the origin that is not only a list of agents.
    pub async fn event(&mut self) -> OriginEvent {
        loop {
            match self.any_event().await {
                OriginEvent::Agents(_) => {}
                other => return other,
            }
        }
    }

    pub async fn any_event(&mut self) -> OriginEvent {
        soon(self.events.recv()).await.expect("the origin is gone")
    }

    pub async fn snapshot(&mut self) -> (Vec<Card>, Vec<yebisu_bell_core::fleet::Agent>) {
        match self.event().await {
            OriginEvent::Snapshot { cards, agents, .. } => (cards, agents),
            other => panic!("no snapshot: {other:?}"),
        }
    }

    pub async fn send(&self, event: SourceEvent) {
        soon(self.sources.send(event))
            .await
            .expect("the origin is gone");
    }

    pub fn episode(&mut self) -> Episode {
        self.next_episode += 1;
        Episode(self.next_episode)
    }

    /// Lets the Claude hook ask, and waits until the devices would see it.
    pub async fn ask(&mut self, ask: Ask) -> Question {
        self.ask_from(SourceName::ClaudeHook, None, ask).await
    }

    pub async fn ask_from(
        &mut self,
        source: SourceName,
        agent: Option<AgentKey>,
        ask: Ask,
    ) -> Question {
        let episode = self.episode();
        let (channel, answer) = oneshot::channel();
        self.send(asked(source, episode, agent, ask, Channel::Once(channel)))
            .await;
        match self.event().await {
            OriginEvent::Asked { card, .. } => Question {
                card: *card,
                episode,
                answer,
            },
            other => panic!("not asked: {other:?}"),
        }
    }

    pub async fn closed(&mut self) -> (QuestionId, Closed, Option<(DeviceId, RequestId)>) {
        match self.event().await {
            OriginEvent::Closed {
                question,
                reason,
                by,
                ..
            } => (question, reason, by),
            other => panic!("not closed: {other:?}"),
        }
    }

    /// Sends one answer, as the hub does.
    pub async fn answer(&self, answer: Answer) -> Outcome {
        soon(self.origin.answer(answer)).await
    }

    /// Makes the owner task look at its clock: it handles one request.
    pub async fn poke(&self) {
        let _ = soon(self.origin.evidence(QuestionId::from_bytes([0; 16]))).await;
    }

    /// Ends the origin and returns its directory, for a next run.
    pub async fn end(self) -> (Temp, Arc<FakeClock>) {
        self.stop.send(true).unwrap();
        soon(self.task).await.unwrap().unwrap();
        (self.temp, self.clock)
    }

    /// Stops the process without any goodbye.
    pub async fn crash(self) -> (Temp, Arc<FakeClock>) {
        self.task.abort();
        let _ = self.task.await;
        (self.temp, self.clock)
    }

    pub fn events_on_disk(&self) -> Vec<Event> {
        events(&self.temp.state())
    }
}

pub fn asked(
    source: SourceName,
    episode: Episode,
    agent: Option<AgentKey>,
    ask: Ask,
    channel: Channel,
) -> SourceEvent {
    SourceEvent::Asked {
        source,
        episode,
        agent,
        ask: Box::new(ask),
        channel,
        seen_mono_ms: 1_000,
        lifetime_ms: HOUR,
        attended: false,
        repeats: None,
    }
}

/// Every line on disk; damage fails the test.
pub fn lines(state: &StateDir) -> Vec<Line> {
    record::read(state)
        .unwrap()
        .map(|item| match item.unwrap() {
            Item::Line(line) => line,
            Item::Damaged(damage) => panic!("damaged record: {damage:?}"),
        })
        .collect()
}

pub fn events(state: &StateDir) -> Vec<Event> {
    lines(state).into_iter().map(|line| line.event).collect()
}

/// Whether the commit of `request` is on disk now.
pub fn is_committed(state: &StateDir, question: QuestionId, request: RequestId) -> bool {
    record::read(state).unwrap().any(|item| {
        matches!(item, Ok(Item::Line(Line { event: Event::Committed { question: q, request: r, .. }, .. }))
            if q == question && r == request)
    })
}

/// The agent takes the answer and says so.
pub async fn take(question: &mut Question, result: HandOver) -> HandOff {
    let hand_off = soon(&mut question.answer).await.expect("no answer came");
    let (unused, _) = oneshot::channel();
    let done = hand_off.done;
    done.send(result).expect("nobody waits for the result");
    HandOff {
        commit: hand_off.commit,
        right: hand_off.right,
        done: unused,
    }
}

/// Fails instead of hanging.
pub async fn soon<F: IntoFuture>(future: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(20), future)
        .await
        .expect("took too long")
}

pub fn is_missing<T>(result: &Result<T>) -> bool {
    matches!(result, Err(Error::NotFound(_)))
}

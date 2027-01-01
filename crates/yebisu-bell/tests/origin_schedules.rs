#![allow(clippy::unwrap_used, clippy::expect_used)]
//! 1,000 random interleavings of agents, terminals, devices, clocks, gaps,
//! stops and crashes. The judge below shares no code with the origin: it reads
//! the raw bytes of the record and compares them with what the agents received
//! and what the devices signed.

mod origin_support;

use origin_support::{
    Device, Rig, Setup, Temp, approval, asked, fresh_request, is_committed, pane, restart, soon,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Semaphore, broadcast, mpsc, oneshot},
    task::JoinSet,
};
use yebisu_bell::{
    origin::{OriginEvent, OriginHandle, task::Limits},
    source::{Channel, Episode, HandOff, Observed, SourceEvent, SourceName},
};
use yebisu_bell_core::{
    answer::{Answer, PartAnswer},
    card::Card,
    desk::{Closed, HandOver, Outcome},
    fleet::AgentState,
    id::Digest,
    trust::Level,
};

const SCHEDULES: u64 = 1_000;
const AT_ONCE: usize = 12;
/// Long enough for a busy machine, so most hand-overs end with a word.
const HAND_OVER: Duration = Duration::from_millis(150);

/// splitmix64: a failing schedule is named by its number.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    fn fork(&mut self) -> Self {
        Self(self.next())
    }

    async fn pause(&mut self) {
        match self.below(4) {
            0 => {}
            1 => tokio::task::yield_now().await,
            _ => tokio::time::sleep(Duration::from_millis(self.below(5))).await,
        }
    }
}

/// What an agent received. Its own command says which question it asked.
#[derive(Clone, Debug)]
struct Received {
    command: String,
    question: String,
    request: String,
    device: String,
    answers: Vec<PartAnswer>,
    reply: Option<String>,
    /// What the agent told the origin; `None` when it said nothing, or too late.
    said: Option<HandOver>,
    /// The commit was on disk when the answer arrived.
    recorded: bool,
}

/// One press and every result its copies got.
#[derive(Clone, Debug)]
struct Pressed {
    command: String,
    answer: Answer,
    /// It fits the card, so it may be applied.
    fits: bool,
    outcomes: Vec<Outcome>,
    /// What the next run said to the same press.
    again: Option<Outcome>,
}

impl Pressed {
    /// The results that say for certain what the origin decided.
    fn certain(&self) -> Vec<Outcome> {
        let mut certain = self.outcomes.clone();
        certain.retain(|one| !matches!(one, Outcome::HostUnreachable | Outcome::Unknown));
        certain.dedup();
        certain
    }
}

#[derive(Default)]
struct Log {
    received: Mutex<Vec<Received>>,
    pressed: Mutex<Vec<Pressed>>,
    /// Commands whose agents went on without an answer.
    at_terminal: Mutex<HashSet<String>>,
    /// Presses on their way. Patient agents wait for them, however slow the
    /// signatures are on this machine.
    pressing: AtomicUsize,
    /// Nothing new will happen by itself.
    calm: AtomicBool,
}

impl Log {
    /// How long nobody touches the terminal: until something random, or until
    /// no press can come any more.
    async fn patience(&self, random: &mut Random) {
        if random.below(3) == 0 {
            return tokio::time::sleep(Duration::from_millis(random.below(60))).await;
        }
        loop {
            tokio::time::sleep(Duration::from_millis(15)).await;
            if self.calm.load(Ordering::SeqCst) && self.pressing.load(Ordering::SeqCst) == 0 {
                return;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thousand_schedules_keep_every_promise() {
    let places = Arc::new(Semaphore::new(AT_ONCE));
    let mut running = JoinSet::new();
    let mut applied = 0;
    for number in 0..SCHEDULES {
        let place = Arc::clone(&places).acquire_owned().await.unwrap();
        running.spawn(async move {
            let applied = schedule(number).await;
            drop(place);
            applied
        });
        while let Some(done) = running.try_join_next() {
            applied += done.expect("a schedule failed");
        }
    }
    while let Some(done) = running.join_next().await {
        applied += done.expect("a schedule failed");
    }
    // The schedules must also get answers through, or they prove nothing.
    assert!(applied > 300, "only {applied} answers were applied");
}

/// Runs one schedule and judges it. Returns how many answers were applied.
async fn schedule(number: u64) -> usize {
    let mut random = Random(number);
    let limits = Limits {
        hand_over: HAND_OVER,
        // Sometimes the hub is so slow that it mostly gets snapshots.
        events: if random.below(4) == 0 { 2 } else { 64 },
        // And sometimes so hasty that answers grow too old on their way.
        patience: Duration::from_millis(if random.below(4) == 0 { 5 } else { 10_000 }),
        ..Limits::default()
    };
    let mut rig = Setup {
        limits,
        ..Setup::default()
    }
    .start();
    let log = Arc::new(Log::default());
    let (cards, _) = broadcast::channel(256);
    let events = std::mem::replace(&mut rig.events, mpsc::channel(1).1);
    let mut devices = JoinSet::new();
    for device in [rig.phone.clone(), rig.watch.clone()] {
        let press = Press {
            device,
            origin: rig.origin.clone(),
            log: Arc::clone(&log),
        };
        devices.spawn(press.all(cards.subscribe(), random.fork()));
    }
    let listener = tokio::spawn(listen(events, cards, random.fork()));

    let mut agents = JoinSet::new();
    for index in 0..2 + random.below(4) {
        let agent = Agent {
            command: format!("schedule {number} question {index}"),
            source: SOURCES[usize::try_from(random.below(3)).unwrap()],
            episode: Episode(index),
            sources: rig.sources.clone(),
            log: Arc::clone(&log),
        };
        agents.spawn(agent.live(rig.temp.state(), random.fork()));
    }
    let crashes = random.below(3) == 0;
    if crashes && random.below(2) == 0 {
        // In the middle of everything.
        disturb(&rig, random.below(12), random.fork()).await;
    } else {
        disturb(&rig, 12, random.fork()).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        log.calm.store(true, Ordering::SeqCst);
        while agents.join_next().await.is_some() {}
    }

    log.calm.store(true, Ordering::SeqCst);
    let temp = if crashes {
        let (temp, clock) = rig.crash().await;
        finish(&mut agents, &mut devices, listener).await;
        let rig = restart(temp, clock).await;
        ask_again(&rig, &log).await;
        rig.end().await.0
    } else {
        let (temp, _) = rig.end().await;
        finish(&mut agents, &mut devices, listener).await;
        temp
    };
    judge(number, &temp, &log, crashes)
}

const SOURCES: [SourceName; 3] = [SourceName::ClaudeHook, SourceName::Codex, SourceName::Herdr];

async fn finish(
    agents: &mut JoinSet<()>,
    devices: &mut JoinSet<()>,
    listener: tokio::task::JoinHandle<()>,
) {
    soon(listener).await.unwrap();
    while let Some(done) = soon(agents.join_next()).await {
        done.unwrap();
    }
    while let Some(done) = soon(devices.join_next()).await {
        done.unwrap();
    }
}

/// The hub: shows every card once to the devices, in whatever way it came.
async fn listen(
    mut events: mpsc::Receiver<OriginEvent>,
    cards: broadcast::Sender<Card>,
    mut random: Random,
) {
    let mut open = HashSet::new();
    let mut ended = HashSet::new();
    while let Some(event) = events.recv().await {
        match event {
            OriginEvent::Snapshot { cards: all, .. } => {
                let now: HashSet<_> = all.iter().map(|card| card.question).collect();
                ended.extend(open.difference(&now).copied());
                for card in all {
                    assert!(!ended.contains(&card.question), "an ended question is back");
                    if open.insert(card.question) {
                        let _ = cards.send(card);
                    }
                }
                open = now;
            }
            OriginEvent::Asked { card, .. } => {
                assert!(!ended.contains(&card.question));
                assert!(open.insert(card.question), "asked twice");
                let _ = cards.send(*card);
            }
            OriginEvent::Closed { question, .. } => {
                assert!(open.remove(&question), "closed without being open");
                assert!(ended.insert(question), "closed twice");
            }
            OriginEvent::Agents(_) => {}
        }
        random.pause().await;
    }
}

/// Moves the clock, breaks sources and changes agents.
async fn disturb(rig: &Rig, steps: u64, mut random: Random) {
    for _ in 0..steps {
        random.pause().await;
        let source = SOURCES[usize::try_from(random.below(3)).unwrap()];
        match random.below(12) {
            0 => rig.send(SourceEvent::Gap { source }).await,
            1..=4 => rig.clock.advance(random.below(2_500)),
            5..=7 => {
                let state = AgentState::Working;
                let agents = (0..random.below(4))
                    .map(|number| Observed {
                        key: pane(&number.to_string()),
                        name: "claude".to_owned(),
                        place: String::new(),
                        state,
                        terminal: true,
                    })
                    .collect();
                rig.send(SourceEvent::Agents { source, agents }).await;
            }
            _ => rig.poke().await,
        }
    }
}

struct Agent {
    command: String,
    source: SourceName,
    episode: Episode,
    sources: mpsc::Sender<SourceEvent>,
    log: Arc<Log>,
}

impl Agent {
    /// Asks once, waits as long as nobody answers at the terminal, and does
    /// what real sources do, failures included.
    async fn live(self, state: yebisu_bell::paths::StateDir, mut random: Random) {
        random.pause().await;
        let (channel, mut answer) = oneshot::channel();
        let ask = approval(&self.command);
        let key = (random.below(2) == 0).then(|| pane(&random.below(4).to_string()));
        let mut event = asked(self.source, self.episode, key, ask, Channel::Once(channel));
        if let SourceEvent::Asked { lifetime_ms, .. } = &mut event {
            *lifetime_ms = 1_000 + random.below(20_000);
        }
        // After a crash nobody listens, and the agent asks at its terminal.
        let _ = self.sources.send(event).await;
        let hand_off = tokio::select! {
            result = &mut answer => match result {
                Ok(hand_off) => Some(hand_off),
                // The origin let go: expired, withdrawn or stopped.
                Err(_) => return,
            },
            // Somebody presses a key at the terminal.
            () = self.log.patience(&mut random) => None,
        };
        let hand_off = hand_off.or_else(|| {
            // What arrived before the key still counts, as in a real source.
            answer.close();
            answer.try_recv().ok()
        });
        let Some(hand_off) = hand_off else {
            self.log.at_terminal.lock().unwrap().insert(self.command);
            // One in four sources forgets to say so.
            if random.below(4) != 0 {
                let ended = SourceEvent::Ended {
                    source: self.source,
                    episode: self.episode,
                    how: Closed::AnsweredAtTerminal,
                };
                let _ = self.sources.send(ended).await;
            }
            return;
        };
        self.receive(hand_off, state, random).await;
    }

    async fn receive(
        self,
        hand_off: HandOff,
        state: yebisu_bell::paths::StateDir,
        mut random: Random,
    ) {
        let HandOff { commit, done, .. } = hand_off;
        let (question, request) = (commit.question, commit.request);
        let recorded = tokio::task::spawn_blocking(move || is_committed(&state, question, request))
            .await
            .unwrap();
        random.pause().await;
        let mut said = match random.below(8) {
            0 => Some(HandOver::Lost),
            1 => Some(HandOver::Unknown),
            2 => None,
            3 => {
                tokio::time::sleep(HAND_OVER + Duration::from_millis(50)).await;
                Some(HandOver::Applied)
            }
            4 => Some(HandOver::Started),
            _ => Some(HandOver::Applied),
        };
        match said {
            Some(result) if done.send(result).is_err() => said = None,
            _ => {}
        }
        self.log.received.lock().unwrap().push(Received {
            command: self.command,
            question: question.to_string(),
            request: request.to_string(),
            device: commit.device.to_string(),
            answers: commit.answers,
            reply: commit.reply,
            said,
            recorded,
        });
        if matches!(said, Some(HandOver::Applied | HandOver::Started)) {
            let resumed = SourceEvent::Resumed {
                source: self.source,
                episode: self.episode,
                seen_mono_ms: 0,
            };
            let _ = self.sources.send(resumed).await;
        }
    }
}

#[derive(Clone)]
struct Press {
    device: Device,
    origin: OriginHandle,
    log: Arc<Log>,
}

impl Press {
    /// Presses something on nearly every card, often late and sometimes twice.
    async fn all(self, mut cards: broadcast::Receiver<Card>, mut random: Random) {
        let mut presses = JoinSet::new();
        let mut before: Option<Card> = None;
        while let Ok(card) = cards.recv().await {
            for _ in 0..random.below(3) {
                self.log.pressing.fetch_add(1, Ordering::SeqCst);
                let (answer, fits) = self.answer(&card, before.as_ref(), &mut random);
                let press = self.clone();
                let command = card.body.clone();
                presses.spawn(press.send(command, answer, fits, random.fork()));
            }
            before = Some(card);
        }
        while let Some(done) = presses.join_next().await {
            done.unwrap();
        }
    }

    /// What this device sends for `card`, and whether it fits and may arrive.
    fn answer(&self, card: &Card, other: Option<&Card>, random: &mut Random) -> (Answer, bool) {
        let press = |choice, level| self.device.unsigned(card, choice, level, fresh_request());
        let mut answer = press("c1", Level::Unlocked);
        let fits = match random.below(16) {
            0 => {
                answer.level = Level::Locked;
                false
            }
            1 => {
                answer = press("c3", Level::Unlocked);
                false
            }
            2 => {
                answer.digest = Digest::from_bytes([1; 32]);
                false
            }
            3 => {
                // Changed on the way, after it was signed.
                let mut signed = self.device.signed(answer);
                signed.answers[0].choices[0] = "c2".to_owned();
                return (signed, false);
            }
            // The buttons of one question with the number of another.
            4 => other.is_none_or(|other| {
                answer.question = other.question;
                false
            }),
            5 | 6 => {
                answer.answers.clear();
                answer.reply = Some("no, use make".to_owned());
                true
            }
            7 | 8 => {
                answer = press("c2", Level::Locked);
                true
            }
            _ => true,
        };
        (self.device.signed(answer), fits)
    }

    async fn send(self, command: String, answer: Answer, fits: bool, mut random: Random) {
        let mut copies = JoinSet::new();
        for _ in 0..1 + random.below(2) {
            let (origin, answer) = (self.origin.clone(), answer.clone());
            let mut random = random.fork();
            copies.spawn(async move {
                random.pause().await;
                random.pause().await;
                let deciding = origin.answer(answer);
                if random.below(8) == 0 {
                    // Goes away, at any point of the way to the agent, and so
                    // knows as little as after a broken connection.
                    let patience = Duration::from_millis(random.below(20));
                    let decided = tokio::time::timeout(patience, deciding).await;
                    return decided.unwrap_or(Outcome::Unknown);
                }
                soon(deciding).await
            });
        }
        let outcomes = copies.join_all().await;
        self.log.pressing.fetch_sub(1, Ordering::SeqCst);
        self.log.pressed.lock().unwrap().push(Pressed {
            command,
            answer,
            fits,
            outcomes,
            again: None,
        });
    }
}

/// After a restart every device repeats every press.
async fn ask_again(rig: &Rig, log: &Log) {
    let answers: Vec<Answer> = {
        let pressed = log.pressed.lock().unwrap();
        pressed.iter().map(|press| press.answer.clone()).collect()
    };
    for (index, answer) in answers.into_iter().enumerate() {
        let outcome = rig.answer(answer).await;
        log.pressed.lock().unwrap()[index].again = Some(outcome);
    }
}

/// What the raw record says about one question.
#[derive(Debug, Default)]
struct Story {
    committed: Option<(String, String)>,
    handed: Option<String>,
    decided: Option<String>,
    resolved: Option<String>,
}

fn judge(number: u64, temp: &Temp, log: &Log, crashed: bool) -> usize {
    let received = log.received.lock().unwrap().clone();
    let pressed = log.pressed.lock().unwrap().clone();
    let at_terminal = log.at_terminal.lock().unwrap().clone();
    let stories = read_stories(number, temp);

    let mut questions = HashSet::new();
    let mut commands = HashSet::new();
    for one in &received {
        assert!(
            one.recorded,
            "{number}: handed over before the disk: {one:?}"
        );
        assert!(questions.insert(&one.question), "{number}: twice: {one:?}");
        assert!(commands.insert(&one.command), "{number}: twice: {one:?}");
        // Exactly the bytes that one device signed for exactly this question.
        let press = pressed
            .iter()
            .find(|press| press.answer.request.to_string() == one.request)
            .unwrap_or_else(|| panic!("{number}: nobody pressed {one:?}"));
        assert!(press.fits, "{number}: a refused press arrived: {press:?}");
        assert_eq!(press.command, one.command, "{number}: another question");
        assert_eq!(press.answer.question.to_string(), one.question);
        assert_eq!(press.answer.device.to_string(), one.device);
        assert_eq!(press.answer.answers, one.answers);
        assert_eq!(press.answer.reply, one.reply);
        let story = &stories[&one.question];
        let committed = Some((one.device.clone(), one.request.clone()));
        assert_eq!(story.committed, committed, "{number}: {story:?}");
        if let Some(said) = one.said {
            let handed = story.handed.as_deref();
            // A crash can lose what the agent said, but never invents it.
            let honest = handed == Some(word(said)) || (crashed && handed == Some("unknown"));
            assert!(honest, "{number}: {one:?} {story:?}");
        }
    }
    for (question, story) in &stories {
        for result in [HandOver::Applied, HandOver::Started] {
            if story.handed.as_deref() != Some(word(result)) {
                continue;
            }
            let taken = received
                .iter()
                .any(|one| one.question == *question && one.said == Some(result));
            assert!(taken, "{number}: nobody took {question}: {story:?}");
        }
    }
    for press in &pressed {
        let request = press.answer.request.to_string();
        let one = received.iter().find(|one| one.request == request);
        // All copies of a press get one result, and it outlives a crash.
        let certain = press.certain();
        assert!(certain.len() <= 1, "{number}: {press:?}");
        if let (Some(before), Some(again)) = (certain.first(), &press.again) {
            assert_eq!(before, again, "{number}: {press:?}");
        }
        let all: Vec<&Outcome> = press.outcomes.iter().chain(&press.again).collect();
        for (outcome, result) in [
            (Outcome::Applied, HandOver::Applied),
            (Outcome::Started, HandOver::Started),
        ] {
            if !all.contains(&&outcome) {
                continue;
            }
            let said = one.and_then(|one| one.said);
            assert_eq!(said, Some(result), "{number}: {press:?}");
            assert!(!at_terminal.contains(&press.command), "{number}: {press:?}");
        }
        // The one word that promises that nothing happened and nothing will.
        let unreachable = |outcome: &Outcome| *outcome == Outcome::HostUnreachable;
        if press.outcomes.iter().all(unreachable) {
            let device = press.answer.device.to_string();
            let committed = Some((device, request.clone()));
            let begun = stories.values().any(|story| story.committed == committed);
            assert!(one.is_none() && !begun, "{number}: {press:?}");
        }
        if !press.fits {
            let refused = |outcome: &Outcome| {
                !matches!(outcome, Outcome::Applied | Outcome::Started | Outcome::Lost)
            };
            assert!(all.into_iter().all(refused), "{number}: {press:?}");
            assert!(one.is_none());
        }
    }
    let applied = |one: &&Received| one.said == Some(HandOver::Applied);
    received.iter().filter(applied).count()
}

fn word(result: HandOver) -> &'static str {
    match result {
        HandOver::Applied => "applied",
        HandOver::Started => "started",
        HandOver::Lost => "lost",
        HandOver::Unknown => "unknown",
    }
}

/// Reads the record as text, checks the order of its lines, and returns what
/// happened to each question.
fn read_stories(number: u64, temp: &Temp) -> HashMap<String, Story> {
    let path = temp.path().join("record/2026-12.jsonl");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.ends_with('\n'), "{number}: torn");
    let mut stories: HashMap<String, Story> = HashMap::new();
    let mut epochs: Vec<String> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line: Value = serde_json::from_str(line).unwrap();
        let word = |name: &str| line[name].as_str().unwrap_or_default().to_owned();
        let seq = u64::try_from(index).unwrap() + 1;
        assert_eq!(line["seq"].as_u64(), Some(seq), "{number}");
        let (event, epoch) = (word("event"), word("epoch"));
        if epochs.last() != Some(&epoch) {
            assert!(!epochs.contains(&epoch), "{number}: two runs mixed");
            assert_eq!(event, "start", "{number}: a run without a start");
            epochs.push(epoch);
        }
        let question = word("question");
        if event == "wait" {
            let fresh = stories.insert(question, Story::default()).is_none();
            assert!(fresh, "{number}: a question number used twice");
            continue;
        }
        let Some(story) = stories.get_mut(&question) else {
            // Refused presses may name a question of nobody.
            let other = ["start", "stop", "gap", "answer_received", "answer_decided"];
            assert!(other.contains(&event.as_str()), "{number}: {line}");
            continue;
        };
        let press = (word("device"), word("request"));
        let ended = story.resolved.is_some();
        match event.as_str() {
            "committed" => {
                assert!(!ended && story.committed.is_none(), "{number}: {line}");
                story.committed = Some(press);
            }
            "handed_over" => {
                let same = story.committed.as_ref().is_some_and(|one| one.1 == press.1);
                assert!(!ended && same && story.handed.is_none(), "{number}: {line}");
                story.handed = Some(word("result"));
            }
            "answer_decided" if story.committed.as_ref() == Some(&press) => {
                assert!(!ended && story.decided.is_none(), "{number}: {line}");
                let outcome = line["outcome"]["result"].as_str().unwrap().to_owned();
                assert_eq!(story.handed.as_ref(), Some(&outcome), "{number}: {line}");
                story.decided = Some(outcome);
            }
            "resolved" => {
                assert!(!ended, "{number}: ended twice: {line}");
                assert_eq!(story.committed.is_some(), story.decided.is_some());
                let expected = match story.handed.as_deref() {
                    Some("applied" | "started") => "device",
                    Some("lost") => "terminal",
                    Some(_) => "agent_gone",
                    None => {
                        assert_ne!(word("by"), "device", "{number}: {line}");
                        story.resolved = Some(word("by"));
                        continue;
                    }
                };
                assert_eq!(word("by"), expected, "{number}: {line}");
                story.resolved = Some(word("by"));
            }
            "resumed" => assert!(ended, "{number}: {line}"),
            "answer_received" | "answer_decided" => {}
            other => panic!("{number}: {other} about a question"),
        }
    }
    for (question, story) in &stories {
        assert!(story.resolved.is_some(), "{number}: {question} never ended");
    }
    stories
}

//! Everything one schedule needs, running: the program, the fake Apple, the
//! devices and the agents.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use p256::pkcs8::{EncodePrivateKey as _, LineEnding};
use tokio::sync::MutexGuard;
use tokio::time::{Instant, sleep};

use crate::agent::{Agent, Place};
use crate::apns::Provider;
use crate::apple::{Apple, Parcel};
use crate::blocking::blocking;
use crate::book::Book;
use crate::client::Client;
use crate::device::Device;
use crate::evidence::{DeviceFacts, Evidence, Finding, Life, Line, Span};
use crate::linked::Linked;
use crate::oracle::{missing_gone, missing_lines, prepare, unreleased};
use crate::pairing::{Offer, Outcome};
use crate::profile::Profile;
use crate::program::{Launcher, Program, Sandbox, Setup};
use crate::schedule::{Schedule, Stop};
use crate::turns::{self, Turn};
use crate::way::Passage;
use crate::wire::answer::Answer;
use crate::wire::frame::{b64, hex, unhex};
use crate::wire::keys::{Key, random};
use crate::{Error, Result, record};

/// In the program's configuration, and so on every card.
const HOST_NAME: &str = "trial-host";

pub struct World {
    pub book: Arc<Book>,
    pub profile: Arc<Profile>,
    pub launcher: Launcher,
    pub program: tokio::sync::Mutex<Program>,
    pub apple: Apple,
    pub devices: BTreeMap<String, Arc<Device>>,
    pub agents: Mutex<BTreeMap<String, Arc<Agent>>>,
    pub presses: Mutex<BTreeMap<String, Pressed>>,
    places: Mutex<BTreeMap<String, Arc<Place>>>,
    marks: Mutex<BTreeMap<String, String>>,
    // Last, so that the directory outlives everything that writes into it.
    pub sandbox: Arc<Sandbox>,
    /// The second host, once it has joined.
    pub linked: OnceLock<Linked>,
    pub turns: Mutex<BTreeMap<String, Arc<Turn>>>,
}

#[derive(Clone)]
pub struct Pressed {
    pub device: String,
    pub envelope: Answer,
    pub session_of: Option<String>,
}

fn lives(evidence: &mut Evidence, linked: bool) -> &mut Vec<Life> {
    match evidence.linked.as_mut().filter(|_| linked) {
        Some(linked) => &mut linked.lives,
        None => &mut evidence.lives,
    }
}

/// A lock that cannot stay poisoned: the data is only ever inserted.
pub fn locked<T, R>(mutex: &Mutex<T>, change: impl FnOnce(&mut T) -> R) -> R {
    change(&mut mutex.lock().unwrap_or_else(PoisonError::into_inner))
}

impl World {
    pub async fn open(
        program: &Path,
        schedule: &Schedule,
        profile: Arc<Profile>,
        parent: &Path,
        keep: bool,
    ) -> Result<Arc<Self>> {
        let book = Arc::new(Book::new(&schedule.name));
        let parent = parent.to_owned();
        let sandbox = Arc::new(blocking(move || Sandbox::new(&parent, keep)).await?);
        let launcher = Launcher::new(program, &sandbox, &profile);
        let key = Key::new()?;
        let pem = key
            .secret()
            .to_pkcs8_pem(LineEnding::LF)
            .map_err(|_| Error::Crypto("cannot write the push key"))?;
        let provider = Provider {
            public: key.public(),
            key_id: "TRIALKEY01".to_owned(),
            team_id: "TRIALTEAM1".to_owned(),
            topic: profile.topic.clone(),
        };
        let (key_id, team_id) = (provider.key_id.clone(), provider.team_id.clone());
        let mut devices = BTreeMap::new();
        for plan in &schedule.devices {
            let device = Device::new(plan.clone(), book.clone())?;
            devices.insert(plan.name.clone(), Arc::new(device));
        }
        let receivers = devices.clone();
        let deliver = move |parcel: Parcel| {
            if let Some(device) = receivers.get(&parcel.device) {
                device.receive(parcel);
            }
        };
        let apple = Apple::start(provider, book.clone(), Box::new(deliver)).await?;
        let setup = Setup {
            name: HOST_NAME,
            lifetime_ms: schedule.lifetime_ms,
            apple: apple.address(),
            key_pem: pem.to_string(),
            key_id,
            team_id,
        };
        let parts = (launcher.clone(), sandbox.clone(), profile.clone());
        let make = move || Program::new(parts.0, &parts.1, &parts.2, setup);
        let runner = blocking(make).await?;
        book.with(|evidence| {
            evidence.lifetime_ms = profile.lifetime_ms(schedule.lifetime_ms);
            evidence.host_name = HOST_NAME.to_owned();
            evidence.handover_ms = profile.handover_ms;
            evidence.high_risk.clone_from(&profile.high_risk);
            evidence.expect_resumed = profile.expect_resumed;
        });
        let world = Arc::new(Self {
            book,
            profile,
            launcher,
            program: tokio::sync::Mutex::new(runner),
            apple,
            devices,
            agents: Mutex::default(),
            presses: Mutex::default(),
            places: Mutex::default(),
            marks: Mutex::default(),
            sandbox,
            linked: OnceLock::new(),
            turns: Mutex::default(),
        });
        world.first_start().await?;
        for plan in schedule.devices.iter().filter(|plan| !plan.late) {
            world.pair(&plan.name, true).await?;
        }
        if schedule.linked {
            world.link(program, schedule.lifetime_ms).await?;
        }
        Ok(world)
    }

    pub fn device(&self, name: &str) -> Result<Arc<Device>> {
        self.devices
            .get(name)
            .cloned()
            .ok_or(Error::Shape("a schedule with known devices"))
    }

    /// The port was free a moment ago; if somebody else has it now, another one
    /// will do. Later starts keep theirs, because the devices know it.
    async fn first_start(&self) -> Result<()> {
        if self.start().await.is_ok() {
            return Ok(());
        }
        self.stop(Stop::Kill).await?;
        self.program.lock().await.move_port()?;
        self.book.with(|evidence| {
            evidence.lives.clear();
            evidence.findings.clear();
        });
        blocking({
            let state = self.sandbox.state();
            move || record::forget(&state)
        })
        .await?;
        self.start().await
    }

    pub async fn start(&self) -> Result<()> {
        // Each start may sign a provider token of its own.
        self.apple.allow_new_token();
        self.start_at(false).await
    }

    pub async fn stop(&self, how: Stop) -> Result<()> {
        self.stop_at(false, how).await
    }

    /// The hub's program, or that of the linked host.
    async fn program_at(&self, linked: bool) -> Result<MutexGuard<'_, Program>> {
        Ok(match self.linked.get().filter(|_| linked) {
            Some(linked) => linked.program.lock().await,
            None if linked => return Err(Error::Shape("a schedule with a linked host")),
            None => self.program.lock().await,
        })
    }

    pub async fn start_at(&self, linked: bool) -> Result<()> {
        let from = self.book.now();
        self.book.with(|evidence| {
            lives(evidence, linked).push(Life {
                start: Span { from, to: from },
                stop: None,
                settled: None,
            });
        });
        self.program_at(linked).await?.start().await?;
        let to = self.book.now();
        self.book.with(|evidence| {
            if let Some(life) = lives(evidence, linked).last_mut() {
                life.start.to = to;
            }
        });
        Ok(())
    }

    pub async fn stop_at(&self, linked: bool, how: Stop) -> Result<()> {
        let from = self.book.now();
        self.disturbed(from);
        let clean = self.program_at(linked).await?.stop(how).await?;
        let to = self.book.now();
        self.book.with(|evidence| {
            if let Some(life) = lives(evidence, linked).last_mut() {
                life.stop = Some((how, Span { from, to }));
            }
            if !clean {
                evidence.findings.push(Finding::fault(
                    "stopped_badly",
                    None,
                    "the program had ended by itself or ignored SIGTERM for 5 s",
                ));
            }
        });
        Ok(())
    }

    /// Starts the program again when it ended without being told to.
    pub async fn revive(&self) -> Result<()> {
        let hosts = [false, true].into_iter();
        for linked in hosts.filter(|linked| !linked || self.linked.get().is_some()) {
            if self.program_at(linked).await?.is_running() {
                continue;
            }
            let now = self.book.now();
            self.disturbed(now);
            self.book.with(|evidence| {
                if let Some(life) = lives(evidence, linked).last_mut() {
                    life.stop = Some((Stop::Kill, Span { from: now, to: now }));
                }
                evidence.findings.push(Finding::fault(
                    "crashed",
                    None,
                    "the program ended by itself",
                ));
            });
            self.start_at(linked).await?;
            self.reconnected().await;
        }
        Ok(())
    }

    fn call_limit(&self) -> Duration {
        Duration::from_millis(self.profile.call_ms)
    }

    pub async fn offer(&self) -> Result<(Offer, Arc<Client>)> {
        let offer = Offer::open(&self.launcher, &self.profile.pair, self.call_limit()).await?;
        let address = self.program.lock().await.address();
        let client = Client::new(address, Some(offer.pin), self.call_limit())?;
        Ok((offer, Arc::new(client)))
    }

    pub async fn pair(&self, name: &str, confirm: bool) -> Result<()> {
        let device = self.device(name)?;
        let from = self.book.now();
        let (offer, client) = self.offer().await?;
        let ping = client.call(crate::client::Call::get("/v1/ping")).await?;
        let hub: [u8; 32] = ping
            .json()
            .and_then(|body| body["hub"].as_str().and_then(unhex))
            .ok_or(Error::Shape("GET /v1/ping"))?;
        let claimed = offer.claim(&client, &device, &offer.token).await?;
        let body = claimed.json().unwrap_or_default();
        if claimed.is_success() && !offer.is_code(&device, &body) {
            self.book.find(Finding::wrong(
                "pairing_code",
                None,
                "the six digits are not those of the keys that were sent",
            ));
        }
        let outcome = offer
            .settle(&self.profile, &client, &claimed, confirm)
            .await?;
        let mut facts = DeviceFacts {
            name: name.to_owned(),
            kind: device.plan.kind,
            id: String::new(),
            everyday: b64(&device.everyday.public()),
            presence: device.presence.as_ref().map(|key| b64(&key.public())),
            push_since: None,
            paired: Span { from, to: from },
            revoked: None,
            there: None,
            vouched_by: None,
        };
        let id = match outcome {
            Outcome::Approved { device } => {
                facts.id = hex(&device);
                device
            }
            // It can still try to answer, under an identifier nobody gave it.
            Outcome::Refused(_) => random()?,
        };
        device.paired(client, id, hub);
        let approved = !facts.id.is_empty();
        if approved != confirm {
            self.book.find(if approved {
                Finding::wrong(
                    "paired_unconfirmed",
                    None,
                    "a device was approved although the person said no",
                )
            } else {
                Finding::fault("pairing", None, "a confirmed device was refused")
            });
        }
        facts.paired.to = self.book.now();
        self.book.with(|evidence| {
            evidence.hub = hex(&hub);
            evidence.devices.retain(|known| known.name != name);
            evidence.devices.push(facts);
        });
        if approved && device.plan.push {
            self.new_token(name).await?;
        }
        Ok(())
    }

    pub async fn new_token(&self, name: &str) -> Result<()> {
        let device = self.device(name)?;
        let token = self.apple.register(name, &device.seal)?;
        device.register_push(&token).await?;
        let now = self.book.now();
        self.book.with(|evidence| {
            if let Some(facts) = evidence.devices.iter_mut().find(|d| d.name == name) {
                facts.push_since = Some(now);
            }
        });
        Ok(())
    }

    /// The session and directory of an agent, made on first use.
    pub async fn place(&self, agent: &str, linked: bool) -> Result<Arc<Place>> {
        if let Some(place) = locked(&self.places, |places| places.get(agent).cloned()) {
            return Ok(place);
        }
        let (launcher, sandbox) = match self.linked.get().filter(|_| linked) {
            Some(linked) => (&linked.launcher, &linked.sandbox),
            None => (&self.launcher, &self.sandbox),
        };
        let directory = sandbox.work().join(agent);
        tokio::fs::create_dir_all(&directory)
            .await
            .map_err(|source| Error::File {
                action: "create",
                path: directory.clone(),
                source,
            })?;
        let place = Arc::new(Place::new(
            launcher.clone(),
            self.profile.hook.clone(),
            sandbox.state(),
            directory,
        )?);
        locked(&self.places, |places| {
            places.insert(agent.to_owned(), place.clone())
        });
        Ok(place)
    }

    /// A question whose agent still waits.
    pub fn open_question(&self) -> Option<String> {
        self.book.with(|evidence| {
            let open = |question: &str| {
                let mut asks = evidence.asks.iter();
                asks.any(|ask| ask.question == question && ask.ended_at.is_none())
            };
            let mut episodes = evidence.episodes.iter().rev();
            episodes
                .find(|episode| open(&episode.question))
                .map(|episode| episode.id.clone())
        })
    }

    /// The secret word behind a mark of the schedule.
    pub fn mark(&self, name: &str) -> Result<String> {
        let fresh = format!("mk{}", hex(&random::<6>()?));
        Ok(locked(&self.marks, |marks| {
            marks.entry(name.to_owned()).or_insert(fresh).clone()
        }))
    }

    /// Waits until the record says something, at most `limit_ms`. The record is
    /// the program's own statement; a line that never comes is judged later.
    /// It is that of the host where `question` was asked.
    pub async fn wait_for_line(
        &self,
        question: &str,
        limit_ms: u64,
        wanted: impl Fn(&Line) -> bool,
    ) -> bool {
        let deadline = Instant::now() + Duration::from_millis(limit_ms);
        let wanted = |lines: &[Line]| lines.iter().any(&wanted);
        loop {
            let state = self.state_of(self.is_linked(question));
            if let Ok((lines, _)) = blocking(move || record::read(&state)).await
                && wanted(&lines)
            {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            sleep(Duration::from_millis(5)).await;
        }
    }

    pub async fn wait_resolved(&self, question: &str) -> bool {
        let Some(episode) = crate::directory::current(&self.book, question) else {
            return false;
        };
        self.wait_for_line(question, self.profile.settle_ms, |line| {
            line.event() == "resolved" && line.text("question") == episode.id
        })
        .await
    }

    /// Whether the agent of this question runs on the linked host.
    pub fn is_linked(&self, question: &str) -> bool {
        self.book.with(|evidence| {
            let mut asks = evidence.asks.iter();
            asks.any(|ask| ask.question == question && ask.linked)
        })
    }

    fn state_of(&self, linked: bool) -> PathBuf {
        match self.linked.get().filter(|_| linked) {
            Some(linked) => linked.sandbox.state(),
            None => self.sandbox.state(),
        }
    }

    pub async fn has_line(&self, linked: bool, event: &str, name: &str, id: &str) -> bool {
        let state = self.state_of(linked);
        let read = blocking(move || record::read(&state)).await;
        read.is_ok_and(|(lines, _)| {
            lines
                .iter()
                .any(|line| line.event() == event && line.text(name) == id)
        })
    }

    /// Waits until the program has noticed what happened at the terminals, or
    /// had the time for it.
    async fn noticed(&self) {
        loop {
            let waiting: Vec<(usize, bool, String)> = self.book.with(|evidence| {
                let now = self.book.now();
                let asks = evidence.asks.iter().enumerate();
                let late = asks.filter(|(_, ask)| ask.terminal.is_some() && ask.known_by > now);
                late.filter_map(|(index, ask)| {
                    let mut episodes = evidence.episodes.iter().rev();
                    let episode = episodes.find(|episode| episode.question == ask.question)?;
                    Some((index, ask.linked, episode.id.clone()))
                })
                .collect()
            });
            if waiting.is_empty() {
                return;
            }
            for (index, linked, id) in waiting {
                if self.has_line(linked, "resolved", "question", &id).await {
                    let now = self.book.now();
                    self.book
                        .with(|evidence| evidence.asks[index].known_by = now);
                }
            }
            sleep(Duration::from_millis(5)).await;
        }
    }

    /// Waits until the record holds every line that is due by now. A line that
    /// did not come is missing for good, whatever happens to the program next.
    pub async fn settle(&self) {
        self.noticed().await;
        self.quiet().await;
        let moment = self.book.now();
        self.book.with(|evidence| {
            let linked = evidence.linked.iter_mut();
            let lives = linked.filter_map(|linked| linked.lives.last_mut());
            for life in lives.chain(evidence.lives.last_mut()) {
                life.settled = Some(moment);
            }
        });
        let mut facts = self.book.with(|evidence| evidence.clone());
        prepare(&mut facts);
        let deadline = Instant::now() + Duration::from_millis(self.profile.settle_ms);
        loop {
            let states = (
                self.state_of(false),
                self.linked.get().map(|_| self.state_of(true)),
            );
            let read = move || {
                let there = states.1.map(|state| record::read(&state)).transpose()?;
                Ok((record::read(&states.0)?.0, there.map(|(lines, _)| lines)))
            };
            if let Ok((here, there)) = blocking(read).await {
                facts.record = here;
                if let (Some(linked), Some(there)) = (&mut facts.linked, there) {
                    linked.record = there;
                }
                if missing_lines(&facts).is_empty() {
                    return;
                }
            }
            if Instant::now() > deadline {
                return;
            }
            sleep(Duration::from_millis(5)).await;
        }
    }

    /// Ends the run and returns everything that was seen. `finished` is false
    /// when the schedule could not be carried out to its end.
    pub async fn close(self: Arc<Self>, finished: bool) -> Result<Evidence> {
        if finished {
            if let Some(linked) = self.linked.get() {
                // The end of a run finds the two hosts together.
                linked.way.set(Passage::Open);
                self.reconnected().await;
            }
            self.quiet().await;
            for device in self.devices.values() {
                if self.is_paired(&device.plan.name) {
                    // A refused upload is in the evidence as not acknowledged.
                    let _ = device.upload(&device.everyday, false).await;
                }
            }
        }
        if finished {
            turns::sweep(&self).await?;
        }
        let agents = locked(&self.agents, std::mem::take);
        for (question, agent) in agents {
            let waits = !agent.has_ended();
            if let Ok(agent) = Arc::try_unwrap(agent).map_err(|_| Error::Task) {
                agent.sweep().await;
            }
            if waits && finished {
                self.wait_resolved(&question).await;
            }
        }
        if finished {
            self.settle().await;
            self.compare_devices().await;
        }
        // The linked host first: the hub hears how its last questions ended.
        self.stop_linked(Stop::Terminate).await?;
        self.stop(Stop::Terminate).await?;
        if let Some(linked) = self.linked.get() {
            self.read(&linked.sandbox, true).await?;
        }
        self.read(&self.sandbox, false).await?;
        Ok(self.book.take())
    }

    /// Everything that a program has left behind.
    async fn read(&self, sandbox: &Arc<Sandbox>, linked: bool) -> Result<()> {
        let sandbox = sandbox.clone();
        let read = move || {
            let state = sandbox.state();
            Ok((
                record::read(&state)?,
                record::readable_by_others(&state)?,
                record::read_text(&sandbox.log())?,
            ))
        };
        let ((lines, broken), open, log) = blocking(read).await?;
        self.book.with(|evidence| {
            match evidence.linked.as_mut().filter(|_| linked) {
                Some(linked) => linked.record = lines,
                None => evidence.record = lines,
            }
            for _ in &broken {
                evidence.findings.push(Finding::fault(
                    "record_shape",
                    None,
                    "a line of the record is not a JSON object",
                ));
            }
            if evidence.marks.iter().any(|mark| log.contains(mark)) {
                evidence.findings.push(Finding::fault(
                    "log_leak",
                    None,
                    "the program's log contains text of a question or an answer",
                ));
            }
            if !open.is_empty() {
                evidence.findings.push(Finding::fault(
                    "file_mode",
                    None,
                    format!("others may read {}", open.join(", ")),
                ));
            }
            if log.contains("panicked at") {
                evidence.findings.push(Finding::fault(
                    "panic",
                    None,
                    "a task of the program panicked",
                ));
            }
        });
        Ok(())
    }

    pub fn is_paired(&self, name: &str) -> bool {
        self.book.with(|evidence| {
            evidence
                .devices
                .iter()
                .any(|d| d.name == name && !d.id.is_empty() && d.revoked.is_none())
        })
    }

    /// Waits until every answered agent has its answer and no new push came for
    /// a moment.
    async fn quiet(&self) {
        let deadline = Instant::now() + Duration::from_millis(self.profile.settle_ms);
        // Devices still show closed questions or hooks still wait for closed
        // ones: more should come.
        let busy = || {
            let now = self.book.now();
            self.book
                .with(|e| !missing_gone(e).is_empty() || unreleased(e, now))
        };
        while Instant::now() < deadline && busy() {
            sleep(Duration::from_millis(5)).await;
        }
        let deadline = Instant::now() + Duration::from_millis(self.profile.settle_ms);
        let mut last = (usize::MAX, usize::MAX);
        let mut since = Instant::now();
        while Instant::now() < deadline {
            let seen = self.book.with(|evidence| {
                let open = evidence
                    .asks
                    .iter()
                    .filter(|ask| ask.output_at.is_some() && ask.ended_at.is_none());
                let sending = evidence.pushes.iter().filter(|push| !push.done);
                (evidence.pushes.len(), open.count() + sending.count())
            });
            if seen != last {
                last = seen;
                since = Instant::now();
            } else if seen.1 == 0 && since.elapsed() > Duration::from_millis(80) {
                return;
            }
            sleep(Duration::from_millis(5)).await;
        }
    }
}

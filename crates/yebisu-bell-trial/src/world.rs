//! Everything one schedule needs, running: the program, the fake Apple, the
//! devices and the agents.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use p256::pkcs8::{EncodePrivateKey as _, LineEnding};
use tokio::time::{Instant, sleep};

use crate::agent::{Agent, Place};
use crate::apns::Provider;
use crate::apple::{Apple, Parcel};
use crate::blocking::blocking;
use crate::book::Book;
use crate::client::Client;
use crate::device::Device;
use crate::evidence::{DeviceFacts, Evidence, Finding, Life, Line, Span};
use crate::oracle::{due_resumes, missing_gone, unreleased};
use crate::pairing::{Offer, Outcome};
use crate::profile::{Profile, fill};
use crate::program::{Launcher, Program, Sandbox, Setup};
use crate::schedule::{Schedule, Stop};
use crate::wire::answer::Answer;
use crate::wire::frame::{b64, hex, unhex};
use crate::wire::keys::{Key, random};
use crate::{Error, Result, record};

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
}

#[derive(Clone)]
pub struct Pressed {
    pub device: String,
    pub envelope: Answer,
    pub session_of: Option<String>,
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
            let device = Device::new(plan.clone(), book.clone(), profile.clone())?;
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
            name: "trial-host",
            lifetime_ms: schedule.lifetime_ms,
            apple: apple.address(),
            key_pem: pem.to_string(),
            key_id,
            team_id,
        };
        let parts = (launcher.clone(), sandbox.clone(), profile.clone());
        let make = move || Program::new(parts.0, &parts.1, &parts.2, &setup);
        let runner = blocking(make).await?;
        book.with(|evidence| {
            evidence.lifetime_ms = profile.lifetime_ms(schedule.lifetime_ms);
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
        });
        world.start().await?;
        for plan in schedule.devices.iter().filter(|plan| !plan.late) {
            world.pair(&plan.name, true).await?;
        }
        Ok(world)
    }

    pub fn device(&self, name: &str) -> Result<Arc<Device>> {
        self.devices
            .get(name)
            .cloned()
            .ok_or(Error::Shape("a schedule with known devices"))
    }

    pub async fn start(&self) -> Result<()> {
        let from = self.book.now();
        self.book.with(|evidence| {
            evidence.lives.push(Life {
                start: Span { from, to: from },
                stop: None,
            });
        });
        self.program.lock().await.start().await?;
        let to = self.book.now();
        self.book.with(|evidence| {
            if let Some(life) = evidence.lives.last_mut() {
                life.start.to = to;
            }
        });
        Ok(())
    }

    pub async fn stop(&self, how: Stop) -> Result<()> {
        let from = self.book.now();
        let clean = self.program.lock().await.stop(how).await?;
        let to = self.book.now();
        self.book.with(|evidence| {
            if let Some(life) = evidence.lives.last_mut() {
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
        if self.program.lock().await.is_running() {
            return Ok(());
        }
        let now = self.book.now();
        self.book.with(|evidence| {
            if let Some(life) = evidence.lives.last_mut() {
                life.stop = Some((Stop::Kill, Span { from: now, to: now }));
            }
            evidence.findings.push(Finding::fault(
                "crashed",
                None,
                "the program ended by itself",
            ));
        });
        self.start().await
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
        let body = fill(&self.profile.push_body, &[("token", &token)]);
        device.register_push(&body).await?;
        let now = self.book.now();
        self.book.with(|evidence| {
            if let Some(facts) = evidence.devices.iter_mut().find(|d| d.name == name) {
                facts.push_since = Some(now);
            }
        });
        Ok(())
    }

    /// The session and directory of an agent, made on first use.
    pub async fn place(&self, agent: &str) -> Result<Arc<Place>> {
        if let Some(place) = locked(&self.places, |places| places.get(agent).cloned()) {
            return Ok(place);
        }
        let directory = self.sandbox.work().join(agent);
        tokio::fs::create_dir_all(&directory)
            .await
            .map_err(|source| Error::File {
                action: "create",
                path: directory.clone(),
                source,
            })?;
        let place = Arc::new(Place {
            launcher: self.launcher.clone(),
            hook: self.profile.hook.clone(),
            state: self.sandbox.state(),
            directory,
            session: crate::wire::frame::uuid(&random()?),
        });
        locked(&self.places, |places| {
            places.insert(agent.to_owned(), place.clone())
        });
        Ok(place)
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
    pub async fn wait_for_line(&self, limit_ms: u64, wanted: impl Fn(&Line) -> bool) -> bool {
        self.wait_for_record(limit_ms, |lines| lines.iter().any(&wanted))
            .await
    }

    async fn wait_for_record(&self, limit_ms: u64, wanted: impl Fn(&[Line]) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_millis(limit_ms);
        loop {
            let state = self.sandbox.state();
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
        self.wait_for_line(self.profile.settle_ms, |line| {
            line.event() == "resolved" && line.text("question") == episode.id
        })
        .await
    }

    /// Ends the run and returns everything that was seen.
    pub async fn close(self: Arc<Self>) -> Result<Evidence> {
        self.quiet().await;
        for device in self.devices.values() {
            if self.is_paired(&device.plan.name) {
                // A refused upload is in the evidence as not acknowledged.
                let _ = device.upload(&device.everyday, false).await;
            }
        }
        let agents = locked(&self.agents, std::mem::take);
        for (question, agent) in agents {
            let waits = !agent.has_ended();
            if let Ok(agent) = Arc::try_unwrap(agent).map_err(|_| Error::Task) {
                agent.sweep(&self.book).await;
            }
            if waits {
                self.wait_resolved(&question).await;
            }
        }
        self.quiet().await;
        // Apple's last answers need a moment to reach the record.
        let (sent, resumes) = self.book.with(|e| {
            e.settled_pushes = e.pushes.iter().take_while(|push| push.done).count();
            let resumes: Vec<String> = due_resumes(e).map(|due| due.id.clone()).collect();
            (e.settled_pushes, resumes)
        });
        self.wait_for_record(self.profile.settle_ms, |lines| {
            let resumed = |id: &String| {
                lines
                    .iter()
                    .any(|l| l.event() == "resumed" && l.text("question") == id)
            };
            lines.iter().filter(|l| l.event() == "push_result").count() >= sent
                && resumes.iter().all(resumed)
        })
        .await;
        self.stop(Stop::Terminate).await?;
        let sandbox = self.sandbox.clone();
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
            evidence.record = lines;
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
        Ok(self.book.take())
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

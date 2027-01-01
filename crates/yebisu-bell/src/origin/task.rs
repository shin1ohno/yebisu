//! The owner task: the only owner of this host's desk. It decides one thing
//! after another, waits for nobody but the disk, and lets hand-overs, screens
//! and changes run beside it (docs/bell-contract.md, "How the origin decides").

use super::{
    NO_RIGHT, OriginEvent, OriginHandle, OriginRequest, Roster,
    admit::{Admitted, admit},
    agents::{Agents, Asking},
    answers::Presses,
    care::Care,
    journal::Journal,
    outbox::{Due, Outbox},
    post::Posted,
    questions::{EpisodeOf, Live, Questions},
    signs::Signs,
    terminal::{Place, Relay, Terminals},
};
use crate::{
    Error, Result,
    auth::Age,
    clock::SharedClock,
    random,
    record::{RecordHandle, Recovered},
    source::{Acts, AgentKey, Channel, Episode, Right, SourceEvent, SourceName},
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::{Id, JoinHandle, JoinSet},
};
use yebisu_bell_core::{
    ask::{Ask, Stamp},
    desk::{Closed, Desk, HandOver},
    id::{DeviceId, Epoch, HostId, QuestionId, RequestId},
    record::{EndedBy, Event, Proof},
    report::{SOURCES_GAP, TEST_SOURCE},
};

/// Source events waiting for the owner task; a good size for their channel.
pub const SOURCE_EVENTS: usize = 256;
/// A question nobody could read in time is no question.
const MIN_LIFETIME_MS: u64 = 1_000;
const MAX_FOLDER: usize = 4_096;

/// Everything one origin needs.
pub struct OriginParts {
    pub host: HostId,
    /// This host's name on its cards.
    pub name: watch::Receiver<String>,
    /// What the `start` line says; see [`crate::config::Config::version`].
    pub version: String,
    pub clock: SharedClock,
    pub record: RecordHandle,
    /// What [`crate::record::open`] found; its open waits end first.
    pub recovered: Recovered,
    pub roster: Roster,
    /// The longest a question may stay open; a source may ask for less.
    pub lifetime: Duration,
    /// How much later the devices are told of a question while somebody is at
    /// its terminal.
    pub hold: Duration,
    /// Turns true when the program ends. A dropped sender does not end it.
    pub stop: watch::Receiver<bool>,
    pub signs: Arc<Signs>,
    pub limits: Limits,
}

/// Times and sizes that tests make smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How long an answer or any other request may wait until the origin acts
    /// on it, for the disk above all. What is older is refused.
    pub patience: Duration,
    /// How long a source may take to say what became of an answer.
    pub hand_over: Duration,
    /// The same when the program ends. The service manager does not wait long.
    pub farewell: Duration,
    /// How often sources that went away without a word are looked for.
    pub sweep: Duration,
    /// How long evidence stays readable after its question ended.
    pub keep_evidence: Duration,
    /// Events waiting for the hub before it gets a snapshot instead.
    pub events: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // A phone waits 15 s in all, and five of them belong to the agent.
            patience: Duration::from_secs(10),
            hand_over: Duration::from_secs(5),
            farewell: Duration::from_millis(1_500),
            sweep: Duration::from_secs(5),
            keep_evidence: Duration::from_secs(10 * 60),
            events: 256,
        }
    }
}

/// Starts the owner task. The first event is always a snapshot.
///
/// The task ends when `stop` turns true or every handle is gone: it waits for
/// running hand-overs for a moment and withdraws what is open. The `stop` line is
/// up to the caller, because pushes about these ends have lines too. It ends with
/// an error only when the record cannot take the lines of the start; then no
/// question was opened.
pub fn spawn(
    parts: OriginParts,
    sources: mpsc::Receiver<SourceEvent>,
    terminals: Arc<dyn Terminals>,
) -> (
    OriginHandle,
    mpsc::Receiver<OriginEvent>,
    JoinHandle<Result<()>>,
) {
    let acts = Acts::following(parts.recovered.since_last(parts.clock.wall_ms()));
    let (handle, requests) = OriginHandle::local(parts.host, parts.limits.patience, acts);
    let (outbox, events) = Outbox::new(parts.limits.events);
    let (recovered, stop) = (parts.recovered, parts.stop);
    let owner = Owner {
        host: parts.host,
        name: parts.name,
        version: parts.version,
        epoch: parts.record.epoch(),
        age: Age::new(&*parts.clock),
        clock: parts.clock,
        roster: parts.roster,
        acts: handle.acts.clone(),
        lifetime_ms: millis(parts.lifetime),
        hold_ms: millis(parts.hold),
        limits: parts.limits,
        desk: Desk::new(),
        journal: Journal::new(parts.record),
        questions: Questions::default(),
        agents: Agents::default(),
        outbox,
        presses: Presses::default(),
        handing: JoinSet::new(),
        handing_to: HashMap::new(),
        relay: Relay::new(terminals),
        signs: parts.signs,
        care: Care::default(),
        sweep_at: 0,
    };
    let task = tokio::spawn(owner.run(recovered, sources, requests, stop));
    (handle, events, task)
}

pub(super) struct Owner {
    pub(super) host: HostId,
    pub(super) name: watch::Receiver<String>,
    version: String,
    epoch: Epoch,
    pub(super) clock: SharedClock,
    /// Counts the time that this host slept, which a deadline has to: the card
    /// says when it ends, and the devices go by that.
    age: Age,
    pub(super) roster: Roster,
    pub(super) acts: Acts,
    pub(super) lifetime_ms: u64,
    hold_ms: u64,
    pub(super) limits: Limits,
    pub(super) desk: Desk,
    pub(super) journal: Journal,
    pub(super) questions: Questions,
    agents: Agents,
    outbox: Outbox,
    pub(super) presses: Presses,
    pub(super) handing: JoinSet<HandOver>,
    pub(super) handing_to: HashMap<Id, QuestionId>,
    relay: Relay,
    pub(super) signs: Arc<Signs>,
    pub(super) care: Care,
    sweep_at: u64,
}

/// What the owner task wakes up for.
enum Step {
    Stop,
    Handed(Id, HandOver),
    Source(Option<SourceEvent>),
    Request(Option<Posted>),
    Room,
    Time,
}

struct Asked {
    source: SourceName,
    episode: Episode,
    agent: Option<AgentKey>,
    ask: Box<Ask>,
    channel: Channel,
    seen_mono_ms: u64,
    lifetime_ms: u64,
    attended: bool,
    repeats: Option<Episode>,
}

impl Owner {
    async fn run(
        mut self,
        recovered: Recovered,
        mut sources: mpsc::Receiver<SourceEvent>,
        mut requests: mpsc::Receiver<Posted>,
        mut stop: watch::Receiver<bool>,
    ) -> Result<()> {
        self.begin(recovered).await?;
        self.signs.has_begun();
        let mut listening = true;
        loop {
            let now = self.expire().await;
            self.sweep(now).await;
            self.look_at_disk().await;
            let wake = self.wake_in();
            let step = tokio::select! {
                () = stopped(&mut stop) => Step::Stop,
                Some(done) = self.handing.join_next_with_id() => match done {
                    Ok((id, result)) => Step::Handed(id, result),
                    Err(lost) => Step::Handed(lost.id(), HandOver::Unknown),
                },
                event = sources.recv(), if listening => Step::Source(event),
                request = requests.recv() => Step::Request(request),
                () = self.outbox.room(), if self.outbox.wants_room() => Step::Room,
                () = tokio::time::sleep(wake) => Step::Time,
            };
            match step {
                Step::Stop | Step::Request(None) => break,
                Step::Handed(id, result) => self.handed(id, result).await,
                Step::Source(Some(event)) => self.observe(event).await,
                Step::Source(None) => {
                    // Nobody is left who would report an end.
                    listening = false;
                    self.gap(SOURCES_GAP, |_| true).await;
                }
                Step::Request(Some(request)) => self.serve(request).await,
                Step::Room => self.send_due(),
                Step::Time => {}
            }
        }
        // Nobody looks at these any more, so whoever waits hears it now.
        drop(requests);
        self.end(sources).await;
        Ok(())
    }

    /// Ends what earlier runs left open, before anything new.
    async fn begin(&mut self, recovered: Recovered) -> Result<()> {
        let mut lines = vec![Event::Start {
            host: self.host,
            version: self.version.clone(),
        }];
        lines.extend(recovered.closing);
        self.journal.require(lines).await?;
        for press in recovered.decided {
            self.presses.recorded(press.device, press.request);
            self.desk
                .restore(press.device, press.request, press.content, press.outcome);
        }
        self.send_due();
        Ok(())
    }

    async fn end(&mut self, mut sources: mpsc::Receiver<SourceEvent>) {
        // What sources have already said belongs in the record. A new question
        // does not: dropping it leaves it to the terminal.
        sources.close();
        while let Ok(event) = sources.try_recv() {
            if !matches!(event, SourceEvent::Asked { .. }) {
                self.observe(event).await;
            }
        }
        let until = tokio::time::Instant::now() + self.limits.farewell;
        while !self.handing.is_empty() {
            let next = self.handing.join_next_with_id();
            match tokio::time::timeout_at(until, next).await {
                Ok(Some(Ok((id, result)))) => self.handed(id, result).await,
                Ok(Some(Err(lost))) => self.handed(lost.id(), HandOver::Unknown).await,
                Ok(None) => break,
                // The agent may still take these answers. Nobody will see it.
                Err(_) => {
                    self.handing.abort_all();
                    let late: Vec<Id> = self.handing_to.keys().copied().collect();
                    for id in late {
                        self.handed(id, HandOver::Unknown).await;
                    }
                    break;
                }
            }
        }
        let open = self.desk.withdraw_all();
        self.ended_all(open, Closed::Withdrawn).await;
        self.journal.settle().await;
    }

    async fn observe(&mut self, event: SourceEvent) {
        match event {
            SourceEvent::Asked {
                source,
                episode,
                agent,
                ask,
                channel,
                seen_mono_ms,
                lifetime_ms,
                attended,
                repeats,
            } => {
                let asked = Asked {
                    source,
                    episode,
                    agent,
                    ask,
                    channel,
                    seen_mono_ms,
                    lifetime_ms,
                    attended,
                    repeats,
                };
                self.asked(asked).await;
            }
            SourceEvent::Ended {
                source,
                episode,
                how,
            } => {
                if let Some(question) = self.question_of(source, episode) {
                    self.close(question, without_device(how)).await;
                }
            }
            SourceEvent::Resumed {
                source,
                episode,
                seen_mono_ms,
            } => self.resumed((source, episode), seen_mono_ms).await,
            SourceEvent::Proved {
                source,
                episode,
                result,
            } => self.proved((source, episode), result).await,
            SourceEvent::Moved {
                source,
                episode,
                agent,
            } => {
                if let Some(live) = self.questions.find_mut((source, episode)) {
                    live.place.agent = Some(agent);
                    self.merge_agents();
                }
            }
            SourceEvent::Agents { source, agents } => {
                self.agents.observe(source, agents);
                self.merge_agents();
            }
            SourceEvent::Gap { source } => {
                self.gap(source_name(source), |from| from == source).await;
            }
            SourceEvent::Unreadable { source } => {
                let source = source_name(source).to_owned();
                self.journal.note(vec![Event::Gap { source }]).await;
            }
            SourceEvent::Folder {
                source,
                episode,
                folder,
            } => {
                let usable = folder.is_absolute() && folder.as_os_str().len() <= MAX_FOLDER;
                if usable && let Some(live) = self.questions.find_mut((source, episode)) {
                    live.place.folder = Some(folder);
                }
            }
        }
    }

    async fn asked(&mut self, asked: Asked) {
        let episode = (asked.source, asked.episode);
        let missed = Event::Gap {
            source: source_name(asked.source).to_owned(),
        };
        // A source never reuses an episode. If one does, its earlier question
        // can no longer be told apart from this one.
        if let Some(earlier) = self.question_of(asked.source, asked.episode) {
            self.close(earlier, Closed::Withdrawn).await;
        }
        // Without random bytes there is no question; the record says that one
        // of this source was missed, and the terminal asks alone.
        let Ok(question) = random::question() else {
            return self.journal.note(vec![missed]).await;
        };
        let (now, wall) = (self.now(), self.clock.wall_ms());
        let seen_ago = self.clock.mono_ms().saturating_sub(asked.seen_mono_ms);
        let lifetime = asked.lifetime_ms.min(self.lifetime_ms).max(MIN_LIFETIME_MS);
        let asked_ms = wall.saturating_sub(seen_ago);
        let channel = match asked.channel {
            Channel::Once(channel) => Some(channel),
            Channel::TerminalOnly => None,
        };
        let name = self.name.borrow().clone();
        let stamp = Stamp {
            question,
            host: self.host,
            host_name: &name,
            asked_ms,
            expires_ms: wall.saturating_add(lifetime),
        };
        let Ok(admitted) = admit(*asked.ask, channel.is_some(), stamp) else {
            return self.journal.note(vec![missed]).await;
        };
        let Admitted {
            card,
            evidence,
            answerable,
        } = admitted;
        let held_ms = if asked.attended { self.hold_ms } else { 0 };
        let wait = Event::Wait {
            question,
            host: self.host,
            agent: card.agent.clone(),
            source: source_name(asked.source).to_owned(),
            kind: card.kind.name().to_owned(),
            answerable,
            seen_ms: asked_ms,
            expires_ms: card.expires_ms,
            held_ms,
        };
        // Without this line the question stays at the terminal, as if this
        // program were not installed: dropping the channel says so.
        if self.journal.require(vec![wait.clone()]).await.is_err() {
            // No device hears of it either. The record makes up for these lines
            // once it can, or the score of a week would leave this question out.
            self.journal
                .owe(vec![wait, missed, resolved(question, Closed::Withdrawn)]);
            return;
        }
        let expires_at = now.saturating_add(lifetime);
        self.make_room().await;
        if self.desk.open(card.clone(), expires_at).is_err() {
            // Every other one can be answered. The record shows the wait and
            // that it was not shown.
            self.signs.no_room();
            let line = resolved_by(question, EndedBy::NoRoom, Closed::Withdrawn);
            return self.journal.note(vec![line]).await;
        }
        self.questions.open(Live {
            card: card.clone(),
            episode,
            place: Place {
                agent: asked.agent,
                folder: None,
            },
            evidence: Some(evidence),
            channel,
            expires_at,
            press: None,
            resumed: None,
            proved: None,
            abandoned: false,
        });
        let card = Box::new(card);
        let repeats = asked.repeats;
        let repeats = repeats.and_then(|earlier| self.questions.asked_as((asked.source, earlier)));
        self.outbox.send(OriginEvent::Asked {
            card,
            held_ms,
            repeats,
        });
        self.merge_agents();
    }

    async fn resumed(&mut self, episode: EpisodeOf, seen_mono_ms: u64) {
        if let Some(live) = self.questions.find_mut(episode) {
            if live.press.is_some() {
                // The result of the hand-over is on its way and comes first.
                live.resumed.get_or_insert(seen_mono_ms);
                return;
            }
            // Working again without a device's answer.
            let question = live.card.question;
            self.close(question, Closed::AnsweredAtTerminal).await;
        }
        if let Some(question) = self.questions.resumed(episode) {
            let seen_ms = self.wall_at(seen_mono_ms);
            let resumed = Event::Resumed { question, seen_ms };
            self.journal.note(vec![resumed]).await;
        }
    }

    /// Only a line for the report: the device has its answer already.
    async fn proved(&mut self, episode: EpisodeOf, result: Proof) {
        if let Some(live) = self.questions.find_mut(episode) {
            // An open question has no answer that this could be about.
            if live.press.is_some() {
                live.proved.get_or_insert(result);
            }
            return;
        }
        if let Some((question, request)) = self.questions.proved(episode) {
            let proved = Event::Proved {
                question,
                request,
                result,
            };
            self.journal.note(vec![proved]).await;
        }
    }

    /// The wall clock at a moment of the monotonic one.
    pub(super) fn wall_at(&self, mono_ms: u64) -> u64 {
        let ago = self.clock.mono_ms().saturating_sub(mono_ms);
        self.clock.wall_ms().saturating_sub(ago)
    }

    /// Changes may have been missed: the open questions `of` some sources end.
    async fn gap(&mut self, source: &str, of: impl Fn(SourceName) -> bool) {
        self.journal
            .note(vec![Event::Gap {
                source: source.to_owned(),
            }])
            .await;
        let questions: Vec<QuestionId> = self
            .questions
            .live()
            .iter()
            .filter(|live| of(live.episode.0))
            .map(|live| live.card.question)
            .collect();
        for question in questions {
            self.close(question, Closed::Withdrawn).await;
        }
    }

    /// Ends an open question without a device. One that is being handed over
    /// stays; its hand-over reports the end.
    pub(super) async fn close(&mut self, question: QuestionId, reason: Closed) {
        if self.desk.close(&question, reason) {
            self.ended_all(vec![question], reason).await;
        }
    }

    /// The time that deadlines are in.
    pub(super) fn now(&mut self) -> u64 {
        self.age.now(&*self.clock)
    }

    /// Ends what has expired and returns the time at which nothing more had. The
    /// clock goes on while the disk works, so it is read again after every line.
    pub(super) async fn expire(&mut self) -> u64 {
        loop {
            let now = self.now();
            let expired = self.desk.expire(now);
            if expired.is_empty() {
                self.questions.forget(now);
                return now;
            }
            self.ended_all(expired, Closed::Expired).await;
        }
    }

    /// The desk has closed these; the record, the source and the hub follow.
    async fn ended_all(&mut self, questions: Vec<QuestionId>, reason: Closed) {
        if questions.is_empty() {
            return;
        }
        let lines = questions
            .iter()
            .map(|question| resolved(*question, reason))
            .collect();
        self.journal.note(lines).await;
        for question in questions {
            self.forget_live(question, reason, None, false);
        }
    }

    /// Drops the way to the agent and tells the hub.
    pub(super) fn forget_live(
        &mut self,
        question: QuestionId,
        reason: Closed,
        by: Option<(DeviceId, RequestId)>,
        started: bool,
    ) {
        let until = self.now().saturating_add(millis(self.limits.keep_evidence));
        drop(self.questions.end(&question, until));
        self.outbox.send(OriginEvent::Closed {
            question,
            reason,
            by,
            started,
        });
        self.merge_agents();
    }

    /// Closes questions whose source is gone without a word. A source that is
    /// only about to report the end gets one more round to say how.
    async fn sweep(&mut self, now: u64) {
        if now < self.sweep_at {
            return;
        }
        self.sweep_at = now.saturating_add(millis(self.limits.sweep));
        let gone: Vec<QuestionId> = self
            .questions
            .live_mut()
            .filter(|live| live.channel.as_ref().is_some_and(|to| to.is_closed()))
            .filter_map(|live| {
                std::mem::replace(&mut live.abandoned, true).then_some(live.card.question)
            })
            .collect();
        for question in gone {
            self.close(question, Closed::AnsweredAtTerminal).await;
        }
    }

    fn wake_in(&mut self) -> Duration {
        let now = self.now();
        let sweep = (!self.questions.live().is_empty()).then_some(self.sweep_at);
        let next = self.questions.next().into_iter().chain(sweep).min();
        // Without anything due the task still wakes now and then, which costs
        // nothing and bounds the harm of a clock that jumped.
        Duration::from_millis(next.map_or(60_000, |at| at.saturating_sub(now).clamp(1, 60_000)))
    }

    fn question_of(&mut self, source: SourceName, episode: Episode) -> Option<QuestionId> {
        self.questions
            .find_mut((source, episode))
            .map(|live| live.card.question)
    }

    pub(super) fn send(&mut self, event: OriginEvent) {
        self.outbox.send(event);
    }

    pub(super) fn merge_agents(&mut self) {
        let asking = self.questions.live().iter().map(|live| Asking {
            question: live.card.question,
            agent: live.place.agent.clone(),
            name: live.card.agent.clone(),
            place: live.card.place.clone(),
            asked_ms: live.card.asked_ms,
        });
        if self.agents.merge(asking, self.clock.wall_ms()) {
            self.outbox.agents_changed();
        }
    }

    fn send_due(&mut self) {
        let event = match self.outbox.take_due() {
            Some(Due::Snapshot) => OriginEvent::Snapshot {
                name: self.name.borrow().clone(),
                epoch: self.epoch,
                // Also one that is being handed over: its end is still to come.
                cards: self
                    .questions
                    .live()
                    .iter()
                    .map(|live| live.card.clone())
                    .collect(),
                agents: self.agents.list().to_vec(),
            },
            Some(Due::Agents) => OriginEvent::Agents(self.agents.list().to_vec()),
            None => return,
        };
        self.outbox.send(event);
    }

    /// Every request takes its turn right before something is done about it. One
    /// that cannot is dropped, and whoever asked has heard that already.
    async fn serve(&mut self, Posted { request, turn }: Posted) {
        match request {
            OriginRequest::Answer { answer, reply } => self.answer(*answer, turn, reply).await,
            OriginRequest::Input {
                device,
                agent,
                input,
                reply,
            } => match self.typist(device, &agent) {
                Ok((right, agent)) => self.relay.input(agent, input, right, turn, reply),
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            _ if !turn.take() => {}
            OriginRequest::Evidence { question, reply } => {
                let evidence = self
                    .questions
                    .evidence(&question)
                    .map(|evidence| evidence.to_string())
                    .ok_or(Error::NotFound("evidence"));
                let _ = reply.send(evidence);
            }
            OriginRequest::Changes { question, reply } => match self.questions.place(&question) {
                Some(place) if place != Place::default() => self.relay.changes(place, reply),
                Some(_) => {
                    let _ = reply.send(Err(Error::Unsupported("the agent's folder is not known")));
                }
                None => {
                    let _ = reply.send(Err(Error::NotFound("question")));
                }
            },
            OriginRequest::Screen {
                agent,
                since,
                wait_ms,
                reply,
            } => match self.terminal(&agent) {
                Ok(agent) => self.relay.screen(agent, since, wait_ms, reply),
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
        }
    }

    /// The right of `device` to type, and where.
    fn typist(&self, device: DeviceId, agent: &str) -> Result<(Right, AgentKey)> {
        let right = Right::of(&self.roster, &self.acts, device).ok_or(NO_RIGHT)?;
        Ok((right, self.terminal(agent)?))
    }

    fn terminal(&self, id: &str) -> Result<AgentKey> {
        match self.agents.terminal(id) {
            Some(key) => Ok(key.clone()),
            None if self.agents.known(id) => {
                Err(Error::Unsupported("this agent's terminal cannot be opened"))
            }
            None => Err(Error::NotFound("agent")),
        }
    }
}

/// Waits for the end of the program, and forever when nobody can announce it.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

pub(super) fn resolved(question: QuestionId, reason: Closed) -> Event {
    let by = match reason {
        Closed::Answered => EndedBy::Device,
        Closed::AnsweredAtTerminal => EndedBy::Terminal,
        Closed::Expired => EndedBy::Expiry,
        Closed::Withdrawn | Closed::UnknownQuestion => EndedBy::AgentGone,
    };
    resolved_by(question, by, reason)
}

pub(super) fn resolved_by(question: QuestionId, by: EndedBy, reason: Closed) -> Event {
    Event::Resolved {
        question,
        by,
        reason,
    }
}

/// A source reports ends without a device, whatever word it chose for them.
fn without_device(how: Closed) -> Closed {
    match how {
        Closed::Answered | Closed::AnsweredAtTerminal => Closed::AnsweredAtTerminal,
        Closed::Expired => Closed::Expired,
        Closed::Withdrawn | Closed::UnknownQuestion => Closed::Withdrawn,
    }
}

/// How the record names a source.
fn source_name(source: SourceName) -> &'static str {
    match source {
        SourceName::ClaudeHook => "claude_hook",
        SourceName::Codex => "codex",
        SourceName::Herdr => "herdr",
        SourceName::AskTest => TEST_SOURCE,
    }
}

pub(crate) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

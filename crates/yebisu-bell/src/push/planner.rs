//! The one task that owns what every device was told.

mod farewell;

use super::{
    ActivityStep, ActivityView, EVENTS, Fleet, NEWS, Pace, PushBodies, PushDevice, PushDevices,
    PushEvent, PushNews, PushRecord, Pushes, Running, TokenKind,
    activity::Shown,
    alerted::Alerted,
    deliver::{Content, Delivered, Delivery, TokenFate, Ways},
    line::Line,
    probe::Probe,
    queue::{Again, Closing, End, Notice, Trouble},
    stop::Stop,
};
use crate::{
    Error, OWN_NOTICE, Result,
    apns::{DeviceToken, Host, Sender, Verdict},
    clock::SharedClock,
    random,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{mpsc, watch},
    task::{Id, JoinSet},
    time::Instant,
};
use yebisu_bell_core::{
    card::Card,
    desk::{Closed, MAX_OPEN},
    fleet::MAX_HOSTS,
    id::{DeviceId, QuestionId},
    record::PushStatus,
    report::REPLACES,
};

/// Open questions of all hosts together; the desks and the link keep to it too.
const MAX_QUESTIONS: usize = MAX_OPEN * MAX_HOSTS;
/// A question that only the terminal can answer, and that takes the place of
/// another one of the same agent so soon, is the same one to a person: they came
/// back to the terminal. It alerts nobody a second time.
const REPLACED: Duration = Duration::from_secs(5);
/// After Apple called one device's activity updates too many.
const ACTIVITY_LIMITED: Duration = Duration::from_secs(60);

/// Starts the planner on the current runtime. Without a sender it still writes
/// down whom it could not tell.
pub fn start<R: PushRecord, B: PushBodies>(
    apns: impl Into<Option<Arc<Sender>>>,
    record: R,
    bodies: B,
    clock: SharedClock,
    devices: PushDevices,
    pace: Pace,
) -> Running {
    let (events, incoming) = mpsc::channel(EVENTS);
    let (fleet, fleet_seen) = watch::channel(None);
    let (news, news_seen) = mpsc::channel(NEWS);
    let planner = Planner {
        ways: Arc::new(Ways {
            apns: apns.into(),
            record,
            bodies,
            clock,
            pace,
        }),
        open: Vec::new(),
        withdrawn: VecDeque::new(),
        alerted: Alerted::default(),
        lines: HashMap::new(),
        leaving: HashMap::new(),
        fleet: None,
        running: JoinSet::new(),
        probe: Probe::default(),
        tickets: HashMap::new(),
        news,
    };
    Running {
        pushes: Pushes { events, fleet },
        news: news_seen,
        task: tokio::spawn(planner.run(incoming, devices, fleet_seen)),
    }
}

/// What a running task is about, for when it ends.
#[derive(Debug)]
struct Ticket {
    device: Arc<PushDevice>,
    token: TokenKind,
    about: About,
}

#[derive(Debug)]
enum About {
    Notice(QuestionId),
    Activity(ActivityStep),
    /// Only lines for the record.
    Record,
}

#[derive(Debug)]
enum How {
    Send {
        attempts: u8,
        stop: Stop,
    },
    /// Only written down, with a status and why.
    Note(PushStatus, &'static str),
}

struct Planner<R, B> {
    ways: Arc<Ways<R, B>>,
    /// Open questions of all hosts, oldest first.
    open: Vec<Arc<Card>>,
    /// Questions that were withdrawn a moment ago, and when.
    withdrawn: VecDeque<(Arc<Card>, Instant)>,
    alerted: Alerted,
    lines: HashMap<DeviceId, Line>,
    /// Removed devices that still get their last words.
    leaving: HashMap<DeviceId, Line>,
    fleet: Option<Fleet>,
    running: JoinSet<Delivered>,
    probe: Probe,
    tickets: HashMap<Id, Ticket>,
    news: mpsc::Sender<PushNews>,
}

impl<R: PushRecord, B: PushBodies> Planner<R, B> {
    async fn run(
        mut self,
        mut events: mpsc::Receiver<PushEvent>,
        mut devices: PushDevices,
        mut fleet: watch::Receiver<Option<Fleet>>,
    ) {
        let (mut more_events, mut more_devices, mut more_fleet) = (true, true, true);
        self.devices(&devices.borrow_and_update().clone());
        loop {
            self.send_what_is_due();
            self.probe.look(
                self.waits_for_way(),
                self.ways.apns.as_ref(),
                Instant::now(),
            );
            if !more_events && self.is_idle() {
                return;
            }
            let wake = self.next_wake();
            tokio::select! {
                event = events.recv(), if more_events => match event {
                    Some(event) => self.event(event),
                    None => more_events = false,
                },
                changed = devices.changed(), if more_devices => match changed {
                    Ok(()) => self.devices(&devices.borrow_and_update().clone()),
                    Err(_) => more_devices = false,
                },
                changed = fleet.changed(), if more_fleet => match changed {
                    Ok(()) => self.fleet = fleet.borrow_and_update().clone(),
                    Err(_) => more_fleet = false,
                },
                Some(ended) = self.running.join_next_with_id() => match ended {
                    Ok((id, delivered)) => self.finished(id, Some(delivered)),
                    Err(error) => self.finished(error.id(), None),
                },
                found = self.probe.found() => if found {
                    for line in self.lines.values_mut() {
                        line.queue.way_found();
                    }
                },
                () = tokio::time::sleep_until(wake.unwrap_or_else(Instant::now)),
                    if wake.is_some() => {}
            }
        }
    }

    fn event(&mut self, event: PushEvent) {
        let now = Instant::now();
        match event {
            PushEvent::Asked {
                card,
                held,
                repeats,
            } => {
                if self.open.iter().any(|open| open.question == card.question) {
                    return;
                }
                let room = self.open.len() < MAX_QUESTIONS;
                if room {
                    self.open.push(card.clone());
                }
                let earlier = repeats.filter(|_| room);
                let alerted = earlier.and_then(|earlier| self.alerted.opens(&card, &earlier));
                let same = room && alerted.is_none() && self.replaces(&card, now);
                let due = (!held.is_zero()).then(|| now + held);
                let mut untold = Vec::new();
                for line in self.lines.values_mut() {
                    line.activity.question_changed(true, now, &self.ways.pace);
                    let device = line.device.device;
                    let again = alerted
                        .as_ref()
                        .is_some_and(|alerted| alerted.contains(&device));
                    if same || again && !card.takes_answers() {
                        untold.push((device, PushStatus::Skipped, REPLACES));
                    } else if !(room && line.queue.ask(card.clone(), due)) {
                        untold.push((device, PushStatus::Limited, "queue_full"));
                    } else if again {
                        line.queue.hush(&card.question);
                    }
                }
                for (device, status, reason) in untold {
                    self.note(device, card.clone(), status, reason);
                }
            }
            PushEvent::Closed { question, reason } => {
                let ended = self.open.iter().position(|open| open.question == question);
                let ended = ended.map(|at| self.open.remove(at));
                if let Some(card) = ended {
                    let reached = |line: &&Line| line.queue.may_show(&question);
                    let reached = self.lines.values().filter(reached);
                    let reached = reached.map(|line| line.device.device).collect();
                    let is_withdrawn = reason == Closed::Withdrawn;
                    self.alerted.closes(&card, is_withdrawn.then_some(reached));
                    if is_withdrawn {
                        self.withdrawn.push_back((card, now));
                    }
                }
                let mut never_sent = Vec::new();
                for line in self.lines.values_mut() {
                    line.activity.question_changed(false, now, &self.ways.pace);
                    if let Closing::NeverSent(card) = line.queue.close(&question, reason) {
                        never_sent.push((line.device.device, card));
                    }
                }
                for (device, card) in never_sent {
                    self.note(device, card, PushStatus::Skipped, "closed");
                }
            }
        }
    }

    fn replaces(&mut self, card: &Card, now: Instant) -> bool {
        while let Some((_, at)) = self.withdrawn.front()
            && now.saturating_duration_since(*at) >= REPLACED
        {
            self.withdrawn.pop_front();
        }
        // A host has one notice at a time, and the next one says something new.
        let says_other = |earlier: &Card| card.agent == OWN_NOTICE && earlier.body != card.body;
        !card.takes_answers()
            && self.withdrawn.iter().any(|(earlier, _)| {
                (earlier.host, &earlier.agent, &earlier.place)
                    == (card.host, &card.agent, &card.place)
                    && !says_other(earlier)
            })
    }

    /// A device that is gone from the list gets no more news; see `farewell`.
    fn devices(&mut self, devices: &[PushDevice]) {
        self.part_with(devices);
        let now_ms = self.ways.clock.wall_ms();
        for device in devices {
            match self.lines.get_mut(&device.device) {
                Some(line) => line.replace(device.clone()),
                None => {
                    self.lines
                        .insert(device.device, Line::new(device.clone(), now_ms));
                }
            }
        }
    }

    /// Nothing while this process knows nothing yet: an activity that says "all
    /// quiet" right after a restart would be wrong for a moment.
    fn view(&self) -> Option<ActivityView> {
        let unknown = self.fleet.is_none() && self.open.is_empty();
        if unknown || self.ways.apns.is_none() {
            return None;
        }
        Some(ActivityView {
            card: self.open.first().cloned(),
            open: self.open_count(),
            fleet: self.fleet.clone().unwrap_or_default(),
        })
    }

    fn open_count(&self) -> u32 {
        u32::try_from(self.open.len()).unwrap_or(u32::MAX)
    }

    fn send_what_is_due(&mut self) {
        let now = Instant::now();
        let devices: Vec<DeviceId> = self.lines.keys().copied().collect();
        for device in devices {
            while self.send_notice(device, now) {}
            self.send_activity(device, now);
        }
        self.say_farewell(now);
    }

    /// Starts the next notice of a device; false when there is none now.
    fn send_notice(&mut self, device: DeviceId, now: Instant) -> bool {
        let together = self.ways.pace.together.max(1);
        let Some(line) = self.line(&device) else {
            return false;
        };
        line.queue.wake(now);
        let usable = line.usable(TokenKind::Alert);
        let Some(next) = line.queue.next(together) else {
            return false;
        };
        let content = match next.notice {
            Notice::Ask(card) if next.silent => Content::Again(card),
            Notice::Ask(card) => Content::Ask(card),
            Notice::Gone(card, reason) => Content::Gone(card, reason),
            Notice::Farewell(card) => Content::Farewell(card),
        };
        let Ok(delivery) = self.delivery(device, TokenKind::Alert, content) else {
            let end = End {
                reached: false,
                again: Again::Later(Trouble::Device),
            };
            self.settle(device, &next.question, end);
            return true;
        };
        let how = if usable && self.ways.apns.is_some() {
            How::Send {
                attempts: if next.repeated {
                    1
                } else {
                    self.ways.pace.attempts
                },
                stop: next.stop,
            }
        } else if usable {
            How::Note(PushStatus::Rejected, "no_key")
        } else if delivery.to.alert.is_some() {
            How::Note(PushStatus::Gone, "token_gone")
        } else {
            How::Note(PushStatus::Gone, "no_token")
        };
        self.spawn(delivery, About::Notice(next.question), how);
        true
    }

    fn send_activity(&mut self, device: DeviceId, now: Instant) {
        let Some(view) = self.view() else {
            return;
        };
        let times = (now, self.ways.clock.wall_ms());
        let Some(line) = self.lines.get_mut(&device) else {
            return;
        };
        let Some(due) = line.activity_due(&view, times, &self.ways.pace) else {
            return;
        };
        if due.at > now {
            return;
        }
        let content = Content::Activity {
            step: due.step,
            view: line.activity.send(&due, &view, now),
            urgent: due.urgent,
        };
        let Ok(delivery) = self.delivery(device, due.token(), content) else {
            self.shown(
                device,
                due.step,
                Shown::TryAgain(self.ways.pace.activity_every),
                None,
            );
            return;
        };
        let (calls_back, stop) = Stop::new();
        if let Some(line) = self.lines.get_mut(&device) {
            line.calls_back = Some(calls_back);
        }
        // One attempt: a later one would carry an older state than it could.
        let how = How::Send { attempts: 1, stop };
        self.spawn(delivery, About::Activity(due.step), how);
    }

    fn delivery(
        &mut self,
        device: DeviceId,
        token: TokenKind,
        content: Content,
    ) -> Result<Delivery> {
        let open = match content {
            Content::Farewell(_) => 0,
            _ => self.open_count(),
        };
        let line = self.line(&device).ok_or(Error::NotFound("device"))?;
        let id = random::push()?;
        line.seq += 1;
        Ok(Delivery {
            id,
            to: line.device.clone(),
            token,
            seq: line.seq,
            open,
            content,
        })
    }

    /// Records a question that a device is not told about.
    fn note(
        &mut self,
        device: DeviceId,
        card: Arc<Card>,
        status: PushStatus,
        reason: &'static str,
    ) {
        let Ok(delivery) = self.delivery(device, TokenKind::Alert, Content::Ask(card)) else {
            return;
        };
        self.spawn(delivery, About::Record, How::Note(status, reason));
    }

    fn spawn(&mut self, delivery: Delivery, about: About, how: How) {
        let ticket = Ticket {
            device: delivery.to.clone(),
            token: delivery.token,
            about,
        };
        let ways = self.ways.clone();
        let task = self.running.spawn(async move {
            match how {
                How::Send { attempts, stop } => ways.deliver(&delivery, attempts, &stop).await,
                How::Note(status, reason) => ways.unsent(&delivery, status, reason).await,
            }
        });
        self.tickets.insert(task.id(), ticket);
    }

    /// `delivered` is missing when the task itself failed.
    fn finished(&mut self, id: Id, delivered: Option<Delivered>) {
        let Some(ticket) = self.tickets.remove(&id) else {
            return;
        };
        let device = ticket.device.device;
        if let Some(delivered) = &delivered {
            self.learn(&ticket, delivered);
        }
        let reached = delivered.as_ref().is_some_and(|sent| sent.reached);
        // An answer about a token that was replaced meanwhile says nothing about
        // the new one.
        let replaced = self
            .lines
            .get(&device)
            .is_some_and(|line| !line.is_current(&ticket.device, ticket.token));
        let again = match &delivered {
            _ if replaced && !reached => Again::Anew,
            Some(delivered) if !delivered.again => Again::Never,
            Some(delivered) if delivered.reply.had_no_way() => Again::Later(Trouble::Way),
            Some(delivered) if delivered.reply.verdict == Verdict::Limited => {
                Again::Later(Trouble::Device)
            }
            Some(_) => Again::Later(Trouble::Apple),
            None => Again::Later(Trouble::Device),
        };
        match ticket.about {
            About::Notice(question) => self.settle(device, &question, End { reached, again }),
            About::Activity(step) => {
                let verdict = delivered.map(|delivered| delivered.reply.verdict);
                let shown = match (verdict, again) {
                    (Some(Verdict::Accepted), _) => Shown::Accepted,
                    _ if step == ActivityStep::Start && reached => Shown::Accepted,
                    (_, Again::Anew) => Shown::TryAgain(Duration::ZERO),
                    (Some(Verdict::Limited), _) => Shown::TryAgain(ACTIVITY_LIMITED),
                    (_, Again::Later(_)) => Shown::TryAgain(self.ways.pace.activity_every),
                    (_, Again::Never) => Shown::Refused,
                };
                let token = ticket.device.token(ticket.token).cloned();
                self.shown(device, step, shown, token);
            }
            About::Record => {}
        }
        self.forget_who_left();
    }

    /// Of a device that is there, or of one that leaves.
    fn line(&mut self, device: &DeviceId) -> Option<&mut Line> {
        let line = self.lines.get_mut(device);
        line.or_else(|| self.leaving.get_mut(device))
    }

    fn settle(&mut self, device: DeviceId, question: &QuestionId, end: End) {
        let pace = self.ways.pace.clone();
        if let Some(line) = self.line(&device) {
            line.queue.finish(question, end, Instant::now(), &pace);
        }
    }

    fn shown(
        &mut self,
        device: DeviceId,
        step: ActivityStep,
        shown: Shown,
        token: Option<DeviceToken>,
    ) {
        let times = (Instant::now(), self.ways.clock.wall_ms());
        if let Some(line) = self.lines.get_mut(&device) {
            line.activity.finish(step, shown, token, times);
        }
    }

    /// Takes note of what Apple said about itself, the token and the key.
    fn learn(&mut self, ticket: &Ticket, delivered: &Delivered) {
        if delivered.reply.verdict == Verdict::Accepted {
            for line in self.lines.values_mut() {
                line.queue.outage_over();
            }
        }
        let (device, token) = (ticket.device.device, ticket.token);
        if delivered.reply.verdict == Verdict::Accepted
            && let Some(line) = self.lines.get_mut(&device)
            && line.refused.contains(&token)
            && self
                .news
                .try_send(PushNews::TakenAgain { device, token })
                .is_ok()
        {
            line.refused.remove(&token);
        }
        let reason = delivered.reply.reason.clone();
        // The owner of the list would take news about a replaced token for news
        // about its successor.
        let line = self
            .lines
            .get_mut(&device)
            .filter(|line| line.is_current(&ticket.device, token));
        let news = match (delivered.token, line) {
            (TokenFate::Dead, Some(line)) => {
                line.token_died(&ticket.device, token);
                PushNews::TokenGone {
                    device,
                    token,
                    reason,
                }
            }
            (TokenFate::Elsewhere(works_in), Some(_)) => PushNews::WrongEnvironment {
                device,
                token,
                works_in,
            },
            (TokenFate::Unclear, Some(_)) => PushNews::TokenUnclear { device, token },
            (TokenFate::Alive, _) if delivered.is_refusal() => {
                // Also when the device has just registered again: what is said about
                // the push itself does not hang on the token.
                if let Some(line) = self.lines.get_mut(&device) {
                    line.refused.insert(token);
                }
                PushNews::Refused {
                    device,
                    token,
                    reason,
                }
            }
            _ => return,
        };
        // Nobody listening is no reason to stop; the record has it.
        let _ = self.news.try_send(news);
    }

    /// Where a push would go that waits for a way to Apple.
    fn waits_for_way(&self) -> Option<Host> {
        let mut lines = self.lines.values();
        let line = lines.find(|line| line.queue.waits_for_way())?;
        Some(line.device.environment)
    }

    fn is_idle(&self) -> bool {
        let mut lines = self.lines.values().chain(self.leaving.values());
        self.running.is_empty() && lines.all(|line| line.queue.is_idle())
    }

    fn next_wake(&self) -> Option<Instant> {
        let view = self.view();
        let times = (Instant::now(), self.ways.clock.wall_ms());
        self.lines
            .values()
            .flat_map(|line| {
                let activity = view
                    .as_ref()
                    .and_then(|view| line.activity_due(view, times, &self.ways.pace));
                [line.queue.next_wake(), activity.map(|due| due.at)]
            })
            .flatten()
            .chain(self.probe.next_wake())
            .min()
    }
}

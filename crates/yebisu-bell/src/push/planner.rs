//! The one task that owns what every device was told.

use super::{
    ActivityStep, ActivityView, EVENTS, Fleet, NEWS, Pace, PushBodies, PushDevice, PushDevices,
    PushEvent, PushNews, PushRecord, Pushes, Running, TokenKind,
    activity::{Activity, Due, Shown},
    deliver::{Content, Delivered, Delivery, TokenFate, Ways},
    queue::{Closing, End, Notice, Queue},
};
use crate::{
    Error, Result,
    apns::{DeviceToken, Host, Sender, Verdict},
    clock::SharedClock,
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::{Id, JoinSet},
    time::Instant,
};
use yebisu_bell_core::{
    card::Card,
    desk::MAX_OPEN,
    fleet::MAX_HOSTS,
    id::{DeviceId, PushId, QuestionId},
    record::PushStatus,
};

/// Open questions of all hosts together; the desks and the link keep to it too.
const MAX_QUESTIONS: usize = MAX_OPEN * MAX_HOSTS;
/// After Apple called one device's activity updates too many.
const ACTIVITY_LIMITED: Duration = Duration::from_secs(60);

/// Starts the planner on the current runtime.
pub fn start<R: PushRecord, B: PushBodies>(
    apns: Arc<Sender>,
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
            apns,
            record,
            bodies,
            clock,
            pace,
        }),
        open: Vec::new(),
        lines: HashMap::new(),
        fleet: None,
        running: JoinSet::new(),
        tickets: HashMap::new(),
        news,
    };
    Running {
        pushes: Pushes { events, fleet },
        news: news_seen,
        task: tokio::spawn(planner.run(incoming, devices, fleet_seen)),
    }
}

/// A token Apple called dead, and the registration it came from.
#[derive(Debug, PartialEq, Eq)]
struct Dead {
    token: DeviceToken,
    environment: Host,
    registered_ms: u64,
}

impl Dead {
    fn of(device: &PushDevice, kind: TokenKind) -> Option<Self> {
        Some(Self {
            token: device.token(kind)?.clone(),
            environment: device.environment,
            registered_ms: device.registered_ms,
        })
    }
}

/// Everything about one device.
#[derive(Debug)]
struct Line {
    device: Arc<PushDevice>,
    seq: u64,
    queue: Queue,
    activity: Activity,
    dead: HashMap<TokenKind, Dead>,
}

impl Line {
    /// Counting from the wall clock keeps `seq` growing over a restart, when the
    /// questions of other hosts stay open and their devices remember numbers.
    fn new(device: PushDevice, now_ms: u64) -> Self {
        Self {
            device: Arc::new(device),
            seq: now_ms,
            queue: Queue::default(),
            activity: Activity::default(),
            dead: HashMap::new(),
        }
    }

    fn usable(&self, kind: TokenKind) -> bool {
        Dead::of(&self.device, kind).is_some_and(|token| self.dead.get(&kind) != Some(&token))
    }

    fn activity_due(&self, view: &ActivityView, times: (Instant, u64), pace: &Pace) -> Option<Due> {
        let usable = |kind| self.usable(kind);
        self.activity.due(&self.device, usable, view, times, pace)
    }

    fn replace(&mut self, device: PushDevice) {
        let old = std::mem::replace(&mut self.device, Arc::new(device));
        let changed = |kind| Dead::of(&old, kind) != Dead::of(&self.device, kind);
        if changed(TokenKind::Alert) {
            self.queue.token_changed();
        }
        if old.token(TokenKind::Activity) != self.device.token(TokenKind::Activity) {
            self.activity.token_changed();
        }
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
        stop: watch::Receiver<bool>,
    },
    /// Only written down, with a status and why.
    Note(PushStatus, &'static str),
}

struct Planner<R, B> {
    ways: Arc<Ways<R, B>>,
    /// Open questions of all hosts, oldest first.
    open: Vec<Arc<Card>>,
    lines: HashMap<DeviceId, Line>,
    fleet: Option<Fleet>,
    running: JoinSet<Delivered>,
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
                () = tokio::time::sleep_until(wake.unwrap_or_else(Instant::now)),
                    if wake.is_some() => {}
                else => return,
            }
        }
    }

    fn event(&mut self, event: PushEvent) {
        let now = Instant::now();
        match event {
            PushEvent::Asked(card) => {
                if self.open.iter().any(|open| open.question == card.question) {
                    return;
                }
                let room = self.open.len() < MAX_QUESTIONS;
                if room {
                    self.open.push(card.clone());
                }
                let mut untold = Vec::new();
                for line in self.lines.values_mut() {
                    line.activity.question_changed(true, now);
                    let told =
                        line.device.alert.is_none() || (room && line.queue.ask(card.clone()));
                    if !told {
                        untold.push(line.device.device);
                    }
                }
                for device in untold {
                    self.note(device, card.clone(), PushStatus::Limited, "queue_full");
                }
            }
            PushEvent::Closed { question, reason } => {
                self.open.retain(|open| open.question != question);
                let mut never_sent = Vec::new();
                for line in self.lines.values_mut() {
                    line.activity.question_changed(false, now);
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

    /// A device that is gone from the list gets nothing more, and no further
    /// attempts at what is under way.
    fn devices(&mut self, devices: &[PushDevice]) {
        self.lines.retain(|id, line| {
            let stays = devices.iter().any(|device| device.device == *id);
            if !stays {
                line.queue.stop();
            }
            stays
        });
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
        if self.fleet.is_none() && self.open.is_empty() {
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
    }

    /// Starts the next notice of a device; false when there is none now.
    fn send_notice(&mut self, device: DeviceId, now: Instant) -> bool {
        let Some(line) = self.lines.get_mut(&device) else {
            return false;
        };
        line.queue.wake(now);
        let usable = line.usable(TokenKind::Alert);
        let together = self.ways.pace.together.max(1);
        let Some(next) = line.queue.next(together) else {
            return false;
        };
        let content = match next.notice {
            Notice::Ask(card) => Content::Ask(card),
            Notice::Gone(card, reason) => Content::Gone(card, reason),
        };
        let Ok(delivery) = self.delivery(device, TokenKind::Alert, content) else {
            self.settle(device, &next.question, false, true);
            return true;
        };
        let how = if usable {
            How::Send {
                attempts: if next.repeated {
                    1
                } else {
                    self.ways.pace.attempts
                },
                stop: next.stop,
            }
        } else {
            How::Note(PushStatus::Gone, "token_gone")
        };
        self.spawn(delivery, About::Notice(next.question), how);
        true
    }

    fn send_activity(&mut self, device: DeviceId, now: Instant) {
        let Some(view) = self.view() else {
            return;
        };
        let times = (now, self.ways.clock.wall_ms());
        let line = self.lines.get(&device);
        let Some(due) = line.and_then(|line| line.activity_due(&view, times, &self.ways.pace))
        else {
            return;
        };
        if due.at > now {
            return;
        }
        let content = Content::Activity {
            step: due.step,
            view: view.clone(),
            urgent: due.urgent,
        };
        let delivery = self.delivery(device, due.token(), content);
        if let Some(line) = self.lines.get_mut(&device) {
            line.activity.sent(view, now);
        }
        let Ok(delivery) = delivery else {
            self.shown(
                device,
                due.step,
                Shown::TryAgain(self.ways.pace.activity_every),
                None,
            );
            return;
        };
        // One attempt: a later one would carry an older state than it could.
        let how = How::Send {
            attempts: 1,
            stop: watch::channel(false).1,
        };
        self.spawn(delivery, About::Activity(due.step), how);
    }

    fn delivery(
        &mut self,
        device: DeviceId,
        token: TokenKind,
        content: Content,
    ) -> Result<Delivery> {
        let open = self.open_count();
        let line = self
            .lines
            .get_mut(&device)
            .ok_or(Error::NotFound("device"))?;
        let mut id = [0; PushId::LENGTH];
        getrandom::fill(&mut id).map_err(|_| Error::Random)?;
        line.seq += 1;
        Ok(Delivery {
            id: PushId::from_bytes(id),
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
                How::Send { attempts, stop } => ways.deliver(&delivery, attempts, stop).await,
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
        let again = delivered
            .as_ref()
            .is_none_or(|delivered| delivered.reply.may_work_later());
        match ticket.about {
            About::Notice(question) => {
                let reached = delivered.is_some_and(|delivered| delivered.reached);
                self.settle(device, &question, reached, again);
            }
            About::Activity(step) => {
                let verdict = delivered.map(|delivered| delivered.reply.verdict);
                let shown = match verdict {
                    Some(Verdict::Accepted) => Shown::Accepted,
                    Some(Verdict::Limited) => Shown::TryAgain(ACTIVITY_LIMITED),
                    _ if again => Shown::TryAgain(self.ways.pace.activity_every),
                    _ => Shown::Refused,
                };
                let token = ticket.device.token(ticket.token).cloned();
                self.shown(device, step, shown, token);
            }
            About::Record => {}
        }
    }

    fn settle(&mut self, device: DeviceId, question: &QuestionId, reached: bool, again: bool) {
        if let Some(line) = self.lines.get_mut(&device) {
            let end = End { reached, again };
            line.queue
                .finish(question, end, Instant::now(), &self.ways.pace);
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

    /// Takes note of what Apple said about the token and the key.
    fn learn(&mut self, ticket: &Ticket, delivered: &Delivered) {
        let device = ticket.device.device;
        let reason = delivered.reply.reason.clone();
        let news = match delivered.token {
            TokenFate::Dead => {
                if let Some(line) = self.lines.get_mut(&device)
                    && let Some(dead) = Dead::of(&ticket.device, ticket.token)
                {
                    line.dead.insert(ticket.token, dead);
                }
                PushNews::TokenGone {
                    device,
                    token: ticket.token,
                    reason,
                }
            }
            TokenFate::Elsewhere(works_in) => PushNews::WrongEnvironment {
                device,
                token: ticket.token,
                works_in,
            },
            TokenFate::Alive if delivered.is_refusal() => PushNews::Refused { reason },
            TokenFate::Alive => return,
        };
        // Nobody listening is no reason to stop; the record has it.
        let _ = self.news.try_send(news);
    }

    fn is_idle(&self) -> bool {
        self.running.is_empty() && self.lines.values().all(|line| line.queue.is_idle())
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
            .min()
    }
}

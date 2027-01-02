//! One connection to the hub, as the satellite runs it. Everything the hub asks
//! goes to this host's own origin, which decides as if the hub were not there:
//! it checks each signature against the devices this host trusts.

use super::{
    ALIVE, Error, Result,
    dial::{FromHubEnd, ToHubEnd},
    membership::Membership,
    mirror::Mirror,
    satellite::{Local, show},
    transit::Transit,
    wire::{Ask, BATCH, Copied, FromHub, FromSatellite, Reply, Sent, Trouble},
};
use crate::{
    auth::Age,
    clock::Clock,
    origin::{OriginEvent, OriginHandle},
    record::RecordHandle,
};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{Instant, sleep, sleep_until, timeout},
};
use yebisu_bell_core::record::Line;

/// Requests of the hub under way at once. It keeps to less by itself.
const AT_ONCE: usize = 256;
/// Replies on their way out.
const REPLIES: usize = 32;
/// Between two tries to write down who counts here.
const AGAIN: Duration = Duration::from_secs(3);
/// For the last lines, when this host stops.
const FAREWELL: Duration = Duration::from_millis(800);

pub(super) struct Session<'a> {
    pub(super) clock: &'a dyn Clock,
    pub(super) membership: &'a Arc<Membership>,
    pub(super) record: &'a RecordHandle,
    pub(super) origin: &'a OriginHandle,
    pub(super) typing: bool,
    pub(super) local: &'a watch::Sender<Local>,
}

type Answered = (u64, Reply);
/// The number of one of the hub's lists of devices.
type Number = Option<u64>;

impl Session<'_> {
    pub(super) async fn run(
        self,
        reading: FromHubEnd,
        writing: ToHubEnd,
        transit: Transit,
        age: &mut Age,
        events: &mut mpsc::Receiver<OriginEvent>,
        mirror: &mut Mirror,
    ) -> Result<()> {
        let (replies, answered) = mpsc::channel(REPLIES);
        let (took, taken) = watch::channel(0);
        let (listed, lists) = watch::channel(None);
        let (holds, held) = watch::channel(None);
        tokio::select! {
            ended = self.read(reading, transit, age, replies, &took, &listed) => ended,
            ended = self.write(writing, events, mirror, answered, taken, held) => ended,
            ended = self.keep(lists, &holds) => ended,
        }
    }

    /// Dropping this future gives up every answer that has not begun to reach
    /// its agent: the hub has told the person that nothing is known of it.
    async fn read(
        &self,
        mut reading: FromHubEnd,
        mut transit: Transit,
        age: &mut Age,
        replies: mpsc::Sender<Answered>,
        took: &watch::Sender<u64>,
        listed: &watch::Sender<Number>,
    ) -> Result<()> {
        let mut asked = JoinSet::new();
        loop {
            let message: Sent<FromHub> = tokio::select! {
                message = reading.next() => message?,
                Some(_) = asked.join_next() => continue,
            };
            transit.check(message.at, age.now(self.clock))?;
            match message.say {
                FromHub::Alive => {}
                FromHub::Known(known) => {
                    let number = known.number;
                    let news = self.membership.known(*known);
                    // Their lines come before those of their first answers.
                    news.write(self.record).await;
                    // Written beside the reading: the change holds already.
                    listed.send_replace(number);
                }
                FromHub::Took(seq) => {
                    self.record.copies().taken(seq);
                    self.membership.sent(seq);
                    took.send_replace(seq);
                }
                FromHub::Ask { id, ask } => {
                    if asked.len() >= AT_ONCE {
                        return Err(Error::Protocol("too many requests at once"));
                    }
                    let (origin, typing) = (self.origin.clone(), self.typing);
                    let replies = replies.clone();
                    asked.spawn(async move {
                        let reply = answer(&origin, ask, typing).await;
                        let _ = replies.send((id, reply)).await;
                    });
                }
            }
        }
    }

    /// Writes each list of devices down, and tells the hub only then that it
    /// holds: what this host forgot with a restart would be worth nothing. What
    /// had begun for a device that is no longer on it has to end before, too. That
    /// can take minutes, and the next list is written meanwhile.
    async fn keep(
        &self,
        mut lists: watch::Receiver<Number>,
        holds: &watch::Sender<Number>,
    ) -> Result<()> {
        let (kept, mut written) = watch::channel(None);
        let write = async {
            loop {
                lists.changed().await.map_err(|_| Error::Gone)?;
                let number = *lists.borrow_and_update();
                while self.membership.keep_up().await.is_err() {
                    sleep(AGAIN).await;
                }
                kept.send_replace(number);
            }
        };
        let confirm = async {
            loop {
                written.changed().await.map_err(|_| Error::Gone)?;
                let number = *written.borrow_and_update();
                self.origin.acts().rest(&self.membership.roster()).await;
                holds.send_replace(number);
            }
        };
        tokio::select! {
            ended = write => ended,
            ended = confirm => ended,
        }
    }

    async fn write(
        &self,
        mut writing: ToHubEnd,
        events: &mut mpsc::Receiver<OriginEvent>,
        mirror: &mut Mirror,
        mut answered: mpsc::Receiver<Answered>,
        mut taken: watch::Receiver<u64>,
        mut held: watch::Receiver<Number>,
    ) -> Result<()> {
        let mut n = 1;
        let snapshot = match mirror.snapshot() {
            Some(event) => event,
            None => {
                let first = events.recv().await.ok_or(Error::Gone)?;
                mirror.take(&first);
                show(self.local, mirror);
                first
            }
        };
        let event = FromSatellite::Event { n, event: snapshot };
        writing.send(&event).await?;
        let mut refused = self.membership.refused();
        let refuses = refused.borrow_and_update().clone();
        writing.send(&FromSatellite::Refuses(refuses)).await?;
        let copies = self.record.copies();
        let mut newest = copies.newest();
        // The last line that has left. One batch at a time.
        let mut sent = 0;
        let mut quiet = Instant::now() + ALIVE;
        loop {
            let free = *taken.borrow_and_update() >= sent;
            let batch = if free {
                copies.next(sent, BATCH)
            } else {
                Vec::new()
            };
            let say = tokio::select! {
                biased;
                answered = answered.recv() => {
                    let (id, reply) = answered.ok_or(Error::Gone)?;
                    FromSatellite::Reply { id, reply }
                }
                () = std::future::ready(()), if !batch.is_empty() => {
                    sent = batch.last().map_or(sent, |line| line.seq);
                    self.lines(batch)
                }
                event = events.recv() => {
                    let Some(event) = event else { break };
                    // Before the first wait, so nothing gets between the two.
                    mirror.take(&event);
                    show(self.local, mirror);
                    n += 1;
                    FromSatellite::Event { n, event }
                }
                changed = held.changed() => {
                    changed.map_err(|_| Error::Gone)?;
                    // A hub of an earlier build counts nothing and could not
                    // read this.
                    let Some(number) = *held.borrow_and_update() else {
                        continue;
                    };
                    FromSatellite::Holds(number)
                }
                changed = refused.changed() => {
                    changed.map_err(|_| Error::Gone)?;
                    FromSatellite::Refuses(refused.borrow_and_update().clone())
                }
                changed = newest.changed(), if free => {
                    changed.map_err(|_| Error::Gone)?;
                    continue;
                }
                changed = taken.changed(), if !free => {
                    changed.map_err(|_| Error::Gone)?;
                    continue;
                }
                () = sleep_until(quiet) => FromSatellite::Alive,
            };
            match writing.send(&say).await {
                // A reply that does not fit is no reason to lose the others.
                Err(Error::Protocol(_)) if matches!(say, FromSatellite::Reply { .. }) => {
                    if let FromSatellite::Reply { id, .. } = say {
                        let reply = Reply::Failed(Trouble::Unsupported);
                        writing.send(&FromSatellite::Reply { id, reply }).await?;
                    }
                }
                other => other?,
            }
            quiet = Instant::now() + ALIVE;
        }
        // This host stops: the lines about its last moments still go out.
        let rest = async {
            loop {
                let _ = taken.wait_for(|taken| *taken >= sent).await;
                let batch = copies.next(sent, BATCH);
                let Some(last) = batch.last().map(|line| line.seq) else {
                    return;
                };
                sent = last;
                if writing.send(&self.lines(batch)).await.is_err() {
                    return;
                }
            }
        };
        let _ = timeout(FAREWELL, rest).await;
        Ok(())
    }

    fn lines(&self, lines: Vec<Line>) -> FromSatellite {
        let (wall_ms, mono_ms) = (self.clock.wall_ms(), self.clock.mono_ms());
        let copied = |line: Line| {
            // The monotonic clock is right about this run, except for sleep; the
            // wall clock knows about sleep and earlier runs, unless it was set.
            let by_wall = wall_ms.saturating_sub(line.at_ms);
            let by_mono = mono_ms.saturating_sub(line.mono_ms);
            Copied {
                seq: line.seq,
                at_ms: line.at_ms,
                ago_ms: by_wall.max(by_mono),
                event: line.event,
            }
        };
        FromSatellite::Lines(lines.into_iter().map(copied).collect())
    }
}

/// What this host's origin says to one request.
async fn answer(origin: &OriginHandle, ask: Ask, typing: bool) -> Reply {
    let failed = |error: crate::Error| Reply::Failed(error.into());
    match ask {
        Ask::Answer(answer) => Reply::Decided(origin.answer(*answer).await),
        Ask::Evidence(question) => origin
            .evidence(question)
            .await
            .map_or_else(failed, Reply::Evidence),
        Ask::Changes(question) => origin
            .changes(question)
            .await
            .map_or_else(failed, Reply::Changes),
        Ask::Screen {
            agent,
            since,
            wait_ms,
        } => origin
            .screen(agent, since, wait_ms)
            .await
            .map_or_else(failed, Reply::Screen),
        Ask::Input {
            device: Some(device),
            agent,
            input,
        } if typing => origin
            .input(device, agent, input)
            .await
            .map_or_else(failed, |()| Reply::Typed),
        Ask::Input { .. } => Reply::Failed(Trouble::Unsupported),
    }
}

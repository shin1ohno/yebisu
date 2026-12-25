//! One connection of a satellite, as the hub runs it: events in, requests out.
//! It ends as a whole. Whatever is wrong with it, the satellite comes back with
//! a snapshot, which is cheaper than to guess what was missed.

use super::{
    ALIVE, Error, Result,
    door::Inner,
    frames::{Reading, Writing},
    lane::Lane,
    wire::{Ask, BATCH, Copied, FromHub, FromSatellite, Reply, Trouble},
};
use crate::{
    Error as Failure,
    devices::MAX_DEVICES,
    origin::{Changes, OriginEvent, OriginHandle, OriginRequest, Screen},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep_until},
};
use yebisu_bell_core::{desk::Outcome, id::HostId};

/// Events on their way to the hub. When it is that far behind, the satellite
/// has to wait, and says more in fewer words.
const EVENTS: usize = 64;
/// Requests other than answers that wait for the satellite.
const WAITING: usize = 128;

type Told<T> = oneshot::Sender<Result<T, Failure>>;

/// Who waits for a reply. Unlike answers these end with the connection.
enum Waiting {
    Evidence(Told<String>),
    Changes(Told<Changes>),
    Screen(Told<Screen>),
    Input(Told<()>),
}

impl Waiting {
    fn fail(self, error: Failure) {
        match self {
            Self::Evidence(told) => drop(told.send(Err(error))),
            Self::Changes(told) => drop(told.send(Err(error))),
            Self::Screen(told) => drop(told.send(Err(error))),
            Self::Input(told) => drop(told.send(Err(error))),
        }
    }

    /// The satellite answers what was asked, or it does not follow the rules.
    fn tell(self, reply: Reply) -> Result<()> {
        match (self, reply) {
            (waiting, Reply::Failed(trouble)) => waiting.fail(trouble.into()),
            (Self::Evidence(told), Reply::Evidence(text)) => drop(told.send(Ok(text))),
            (Self::Changes(told), Reply::Changes(changes)) => drop(told.send(Ok(changes))),
            (Self::Screen(told), Reply::Screen(screen)) => drop(told.send(Ok(screen))),
            (Self::Input(told), Reply::Typed) => drop(told.send(Ok(()))),
            _ => return Err(Error::Protocol("a reply does not fit its request")),
        }
        Ok(())
    }

    fn is_over(&self) -> bool {
        match self {
            Self::Evidence(told) => told.is_closed(),
            Self::Changes(told) => told.is_closed(),
            Self::Screen(told) => told.is_closed(),
            Self::Input(told) => told.is_closed(),
        }
    }
}

struct Connection<'a> {
    door: &'a Inner,
    host: HostId,
    lane: &'a Lane,
    /// This connection's number in the lane.
    number: u64,
    waiting: Mutex<HashMap<u64, Waiting>>,
}

pub(super) async fn run(
    door: &Inner,
    host: HostId,
    lane: Arc<Lane>,
    reading: Reading<impl AsyncRead + Unpin>,
    writing: Writing<impl AsyncWrite + Unpin>,
) -> Result<()> {
    let (handle, mut requests) = OriginHandle::new(host);
    let (events, receiver) = mpsc::channel(EVENTS);
    let name = door.book.name(&host).ok_or(Error::Gone)?;
    let attached = door.hub.attach_linked(handle, receiver, name);
    attached.map_err(|_| Error::Protocol("there are too many hosts or questions"))?;
    let connection = Connection {
        door,
        host,
        lane: &lane,
        number: lane.number(),
        waiting: Mutex::default(),
    };
    let (batches, lines) = mpsc::channel(1);
    let (took, taken) = watch::channel(0);
    let mut hosts = door.book.hosts();
    let ended = tokio::select! {
        ended = connection.read(reading, &events, &batches) => ended,
        ended = connection.write(writing, &mut requests, taken) => ended,
        ended = connection.copy(lines, &took) => ended,
        // The hub follows a newer connection of this host, or did not believe
        // what this one said.
        () = events.closed() => Err(Error::Gone),
        _ = hosts.wait_for(|hosts| !hosts.contains(&host)) => Err(Error::Gone),
    };
    // What never left is refused, and nobody has to wonder about it.
    requests.close();
    while let Ok(request) = requests.try_recv() {
        if let OriginRequest::Answer { reply, .. } = request {
            let _ = reply.send(Outcome::HostUnreachable);
        }
    }
    let number = connection.number;
    for (_, waiting) in connection.waiting().drain() {
        // These did leave: keys may have been typed.
        let error = match waiting {
            Waiting::Input(_) => Failure::Undecided,
            _ => Failure::HostUnreachable,
        };
        waiting.fail(error);
    }
    lane.ended(number);
    ended
}

impl Connection<'_> {
    async fn read(
        &self,
        mut reading: Reading<impl AsyncRead + Unpin>,
        events: &mpsc::Sender<OriginEvent>,
        batches: &mpsc::Sender<Vec<Copied>>,
    ) -> Result<()> {
        let mut next = 1;
        loop {
            match reading.next().await? {
                FromSatellite::Alive => {}
                FromSatellite::Event { n, event } => {
                    if n != next {
                        return Err(Error::Protocol("an event is missing"));
                    }
                    next += 1;
                    events.send(event).await.map_err(|_| Error::Gone)?;
                }
                FromSatellite::Reply { id, reply } => self.reply(id, reply)?,
                FromSatellite::Refuses(devices) => {
                    if devices.len() > MAX_DEVICES {
                        return Err(Error::Protocol("there are not so many devices"));
                    }
                    self.door.hub.refuses(&self.host, devices);
                }
                FromSatellite::Lines(lines) => {
                    if lines.is_empty() || lines.len() > BATCH || batches.try_send(lines).is_err() {
                        return Err(Error::Protocol("too many lines at once"));
                    }
                }
            }
        }
    }

    fn reply(&self, id: u64, reply: Reply) -> Result<()> {
        match reply {
            Reply::Decided(outcome) => self.lane.decided(id, outcome),
            reply => {
                let waiting = self.waiting().remove(&id);
                if let Some(waiting) = waiting {
                    waiting.tell(reply)?;
                }
            }
        }
        Ok(())
    }

    fn waiting(&self) -> MutexGuard<'_, HashMap<u64, Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn write(
        &self,
        mut writing: Writing<impl AsyncWrite + Unpin>,
        requests: &mut mpsc::Receiver<OriginRequest>,
        mut taken: watch::Receiver<u64>,
    ) -> Result<()> {
        let door = self.door;
        let mut roster = door.devices.roster();
        let mut news = door.devices.news();
        let mut addresses = door.addresses()?;
        // Whatever changed since the greeting has to come before any answer.
        let known = FromHub::Known(Box::new(door.known(&self.host)?));
        writing.send(&door.sent(known)).await?;
        for (id, answer) in self.lane.again(self.number, door.age_ms()) {
            let ask = Ask::Answer(answer);
            writing.send(&door.sent(FromHub::Ask { id, ask })).await?;
        }
        let mut quiet = Instant::now() + ALIVE;
        loop {
            // In this order: once a device is revoked, no answer goes out before
            // the satellite knows it.
            let say = tokio::select! {
                biased;
                changed = roster.changed() => {
                    changed.map_err(|_| Error::Gone)?;
                    FromHub::Known(Box::new(door.known(&self.host)?))
                }
                changed = news.changed() => {
                    changed.map_err(|_| Error::Gone)?;
                    FromHub::Known(Box::new(door.known(&self.host)?))
                }
                changed = addresses.changed() => {
                    changed.map_err(|_| Error::Gone)?;
                    FromHub::Known(Box::new(door.known(&self.host)?))
                }
                changed = taken.changed() => {
                    changed.map_err(|_| Error::Gone)?;
                    FromHub::Took(*taken.borrow_and_update())
                }
                request = requests.recv() => match self.ask(request.ok_or(Error::Gone)?) {
                    Some(ask) => ask,
                    None => continue,
                },
                () = sleep_until(quiet) => FromHub::Alive,
            };
            writing.send(&door.sent(say)).await?;
            quiet = Instant::now() + ALIVE;
        }
    }

    /// Notes who waits before the request leaves.
    fn ask(&self, request: OriginRequest) -> Option<FromHub> {
        let id = self.lane.number();
        let (waiting, ask) = match request {
            OriginRequest::Answer { answer, reply } => {
                if reply.is_closed() {
                    return None;
                }
                let now_ms = self.door.age_ms();
                self.lane
                    .leaves(id, answer.clone(), reply, self.number, now_ms);
                let ask = Ask::Answer(answer);
                return Some(FromHub::Ask { id, ask });
            }
            OriginRequest::Evidence { question, reply } => {
                (Waiting::Evidence(reply), Ask::Evidence(question))
            }
            OriginRequest::Changes { question, reply } => {
                (Waiting::Changes(reply), Ask::Changes(question))
            }
            OriginRequest::Screen {
                agent,
                since,
                wait_ms,
                reply,
            } => {
                let ask = Ask::Screen {
                    agent,
                    since,
                    wait_ms,
                };
                (Waiting::Screen(reply), ask)
            }
            OriginRequest::Input {
                agent,
                input,
                reply,
            } => (Waiting::Input(reply), Ask::Input { agent, input }),
        };
        if waiting.is_over() {
            return None;
        }
        let mut all = self.waiting();
        if all.len() >= WAITING {
            all.retain(|_, waiting| !waiting.is_over());
        }
        if all.len() >= WAITING {
            waiting.fail(Trouble::Busy.into());
            return None;
        }
        all.insert(id, waiting);
        Some(FromHub::Ask { id, ask })
    }

    /// Writes the satellite's lines down, one batch after another.
    async fn copy(
        &self,
        mut lines: mpsc::Receiver<Vec<Copied>>,
        took: &watch::Sender<u64>,
    ) -> Result<()> {
        while let Some(batch) = lines.recv().await {
            let last = batch.iter().map(|line| line.seq).max().unwrap_or(0);
            let written = self.door.notes.take(self.host, batch).await;
            if !written.map_err(|_| Error::Gone)? {
                self.door.hub.put_out(&self.host);
                return Err(Error::Protocol("more questions than a host may ask"));
            }
            took.send_replace(last);
        }
        Err(Error::Gone)
    }
}

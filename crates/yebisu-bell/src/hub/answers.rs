//! An answer on its way to the host it names, and back.
//!
//! The origin alone decides. What is kept here is what a device was told: the
//! first decision about a press is the only one, however many copies of the
//! envelope arrive, over whatever way and however late. That matters most for a
//! refusal the hub makes itself, because the host never hears of it and would
//! apply a copy that arrives once the link is back, after the person was told
//! that the press had failed and thought again.

use super::{Hub, lock, within};
use crate::{Error, Result};
use std::{
    collections::{HashMap, VecDeque, hash_map::Entry},
    time::Duration,
};
use tokio::sync::watch;
use yebisu_bell_core::{
    answer::Answer,
    desk::Outcome,
    framed,
    id::{DeviceId, Digest, HostId, RequestId},
    record::Event,
};

/// Presses under way to one host at once. Each host has its own places, so one
/// that hangs does not use up those of the others.
const PLACES: usize = 64;
/// Presses remembered once they are not under way any more; the origin's desk
/// remembers as many.
const REMEMBERED: usize = 4_096;
/// How long a device waits for a decision. A phone woken by a notification
/// gets about 30 seconds in all.
pub(super) const DECISION: Duration = Duration::from_secs(20);
/// When the hub stops listening for a decision. The origin may still make it;
/// this only keeps an origin that hangs from using up every place.
pub(super) const PATIENCE: Duration = Duration::from_secs(120);

type Press = (DeviceId, RequestId);

/// A decision of an earlier run, as its `answer_decided` line has it. The third
/// part is the SHA-256 of the signed bytes.
pub type DecidedPress = (DeviceId, RequestId, [u8; 32], Outcome);

/// An answer that a paired device has signed.
#[derive(Debug)]
pub struct Signed(Answer);

/// How far a press got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reached {
    Nothing,
    /// Its `answer_received` line is in the record.
    Record,
    /// Its host may have it, but no decision came back. A copy may ask again:
    /// the host decides only once.
    Host,
    Decided(Outcome),
}

/// Copies wait here for the decision of the first, instead of each taking a
/// place. `None` until its way has ended.
type Ended = watch::Receiver<Option<Reached>>;

#[derive(Debug)]
enum Stage {
    UnderWay(Ended),
    Over(Reached),
}

#[derive(Debug)]
struct Known {
    /// SHA-256 of the signed bytes; `None` when only the record knows of it.
    content: Option<[u8; 32]>,
    stage: Stage,
}

/// What the hub remembers about presses.
#[derive(Debug, Default)]
pub(super) struct Presses {
    known: HashMap<Press, Known>,
    /// Those that are not under way, oldest first.
    order: VecDeque<Press>,
    /// How many are under way to each host. All hosts that are not linked count
    /// as one: a device can name as many of them as it likes.
    busy: HashMap<Option<HostId>, usize>,
}

/// What to do with an envelope that has just arrived.
pub(super) enum Step {
    Told(Outcome),
    Wait(Ended),
    Go {
        /// How far an earlier copy got.
        before: Reached,
        told: watch::Sender<Option<Reached>>,
    },
}

impl Presses {
    pub(super) fn arrived(
        &mut self,
        press: Press,
        content: [u8; 32],
        host: Option<HostId>,
    ) -> Result<Step> {
        let before = match self.known.get(&press) {
            None => Reached::Nothing,
            Some(known) if known.content.is_some_and(|known| known != content) => {
                return Ok(Step::Told(Outcome::Malformed));
            }
            Some(known) => match &known.stage {
                Stage::UnderWay(ended) => return Ok(Step::Wait(ended.clone())),
                Stage::Over(Reached::Decided(outcome)) => return Ok(Step::Told(*outcome)),
                Stage::Over(before) => *before,
            },
        };
        let busy = self.busy.entry(host).or_default();
        if *busy >= PLACES {
            return Err(Error::Busy);
        }
        *busy += 1;
        if before != Reached::Nothing {
            self.order.retain(|known| *known != press);
        }
        let (told, ended) = watch::channel(None);
        let stage = Stage::UnderWay(ended);
        let content = Some(content);
        self.known.insert(press, Known { content, stage });
        Ok(Step::Go { before, told })
    }

    /// Ends what [`Presses::arrived`] began.
    fn ended(&mut self, press: Press, host: Option<HostId>, reached: Reached) {
        if let Some(busy) = self.busy.get_mut(&host) {
            *busy = busy.saturating_sub(1);
            if *busy == 0 {
                self.busy.remove(&host);
            }
        }
        if reached == Reached::Nothing {
            self.known.remove(&press);
        } else if let Some(known) = self.known.get_mut(&press) {
            known.stage = Stage::Over(reached);
            self.keep(press);
        }
    }

    fn remember(&mut self, (device, request, content, outcome): DecidedPress) {
        let press = (device, request);
        // What this run has seen itself is newer than the record of another one.
        if let Entry::Vacant(free) = self.known.entry(press) {
            let stage = Stage::Over(Reached::Decided(outcome));
            let content = Some(content);
            free.insert(Known { content, stage });
            self.keep(press);
        }
    }

    fn remember_left(&mut self, press: Press) {
        if let Entry::Vacant(free) = self.known.entry(press) {
            let stage = Stage::Over(Reached::Host);
            free.insert(Known {
                content: None,
                stage,
            });
            self.keep(press);
        }
    }

    fn keep(&mut self, press: Press) {
        self.order.push_back(press);
        while self.order.len() > REMEMBERED {
            if let Some(oldest) = self.order.pop_front() {
                self.known.remove(&oldest);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn sizes(&self) -> (usize, usize, usize) {
        (self.known.len(), self.order.len(), self.busy.len())
    }
}

/// One press on its way. However its task ends, its place is free again and
/// everybody who waits hears of it.
struct Errand {
    hub: Hub,
    press: Press,
    host: Option<HostId>,
    reached: Reached,
    told: watch::Sender<Option<Reached>>,
}

impl Drop for Errand {
    fn drop(&mut self) {
        lock(&self.hub.0.presses).ended(self.press, self.host, self.reached);
        self.told.send_replace(Some(self.reached));
    }
}

impl Hub {
    /// Checks who signed `answer`. The origin checks it again; here it only
    /// keeps strangers from filling the memory and the record.
    pub fn signed(&self, answer: Answer) -> Result<Signed, Outcome> {
        if answer.check().is_err() {
            return Err(Outcome::Malformed);
        }
        let signed = self
            .0
            .roster
            .borrow()
            .get(&answer.device)
            .is_some_and(|keys| answer.verify(keys).is_ok());
        signed
            .then_some(Signed(answer))
            .ok_or(Outcome::Unauthorized)
    }

    /// Whether no copy of this press has come before.
    pub fn is_new(&self, Signed(answer): &Signed) -> bool {
        let press = (answer.device, answer.request);
        !lock(&self.0.presses).known.contains_key(&press)
    }

    /// Passes an answer to the host it names and waits for the decision. Once
    /// this is called the answer goes through even if the device hangs up. After
    /// an error no decision was reported, and the same press may be sent again.
    pub async fn answer(&self, answer: Answer) -> Result<Outcome> {
        match self.signed(answer) {
            Ok(signed) => self.pass_on(signed).await,
            Err(refused) => Ok(refused),
        }
    }

    /// [`Hub::answer`] for an answer whose signature was checked just now.
    pub async fn pass_on(&self, Signed(answer): Signed) -> Result<Outcome> {
        let press = (answer.device, answer.request);
        let content = framed::sha256(&answer.signed_bytes());
        let host = lock(&self.0.fleet)
            .knows(&answer.host)
            .then_some(answer.host);
        let step = lock(&self.0.presses).arrived(press, content, host)?;
        let mut ended = match step {
            Step::Told(outcome) => return Ok(outcome),
            Step::Wait(ended) => ended,
            Step::Go { before, told } => {
                let ended = told.subscribe();
                let errand = Errand {
                    hub: self.clone(),
                    press,
                    host,
                    reached: before,
                    told,
                };
                let hub = self.clone();
                tokio::spawn(
                    async move { within(PATIENCE, hub.carry(answer, content, errand)).await },
                );
                ended
            }
        };
        let reached = tokio::time::timeout(DECISION, ended.wait_for(Option::is_some))
            .await
            .ok()
            .and_then(|ended| *ended.ok()?);
        match reached {
            Some(Reached::Decided(outcome)) => Ok(outcome),
            Some(Reached::Nothing | Reached::Record) => Err(Error::Stopped("the record")),
            // The host may still decide. The outcome is then remembered, and the
            // device learns it by sending the same press again.
            Some(Reached::Host) | None => Err(Error::Undecided),
        }
    }

    /// Brings a press to its host. The lines are for the hub's record, where the
    /// origin of this host already writes its own; the same ones from here would
    /// make two presses of each. A linked host has a record of its own, and the
    /// two are compared.
    async fn carry(&self, answer: Answer, content: [u8; 32], mut errand: Errand) -> Result<()> {
        let linked = answer.host != self.0.host;
        let before = errand.reached;
        let (question, device, request) = (answer.question, answer.device, answer.request);
        let decided = |outcome| Event::AnswerDecided {
            question,
            device,
            request,
            content: Digest::from_bytes(content).to_string(),
            outcome,
        };
        let mut lines = Vec::new();
        if before == Reached::Nothing {
            lines.push(received(&answer));
        }
        if linked && !lines.is_empty() {
            // Before it leaves, so the record shows how far it came.
            self.0.record.write(std::mem::take(&mut lines)).await?;
            errand.reached = Reached::Record;
        }
        let handle = lock(&self.0.fleet).handle(&answer.host);
        let outcome = match handle {
            Some(handle) => {
                let without = errand.reached;
                errand.reached = Reached::Host;
                let outcome = handle.answer(answer).await;
                if outcome == Outcome::HostUnreachable {
                    errand.reached = without;
                }
                outcome
            }
            None => Outcome::HostUnreachable,
        };
        if outcome == Outcome::HostUnreachable && before == Reached::Host {
            // An earlier copy left and may have been applied, so nobody can say
            // that this press was refused.
            return Err(Error::Undecided);
        }
        lines.push(decided(outcome));
        // Words of the hub, not of an origin: the link broke before the answer
        // left, or after. Without its line such a word would be forgotten with
        // this process, and a copy could be applied after all. So it is not
        // given until the line is written.
        let ours = outcome == Outcome::HostUnreachable || linked && outcome == Outcome::Unknown;
        if ours {
            self.0.record.write(std::mem::take(&mut lines)).await?;
        }
        errand.reached = Reached::Decided(outcome);
        // The device hears it now. The line that is left is about what a linked
        // host decided and has in its own record; it is for the next run here.
        drop(errand);
        if linked && !ours {
            self.0.record.write(lines).await?;
        }
        Ok(())
    }

    /// Tells the hub what was decided in earlier runs, read from the record,
    /// oldest first. Without it a press that was refused because its host was
    /// away could be applied by a copy that arrives after a restart.
    pub fn remember_answers(&self, known: impl IntoIterator<Item = DecidedPress>) {
        let mut presses = lock(&self.0.presses);
        for decided in known {
            presses.remember(decided);
        }
    }

    /// Tells the hub which presses an earlier run had received and not seen
    /// decided, oldest first. They may have reached their host just before that
    /// run ended, so while the host is away nobody can say that they failed.
    pub fn remember_undecided(&self, known: impl IntoIterator<Item = (DeviceId, RequestId)>) {
        let mut presses = lock(&self.0.presses);
        for press in known {
            presses.remember_left(press);
        }
    }
}

fn received(answer: &Answer) -> Event {
    Event::AnswerReceived {
        question: answer.question,
        device: answer.device,
        request: answer.request,
        level: answer.level,
        surface: answer.surface.clone(),
        sent_ms: answer.sent_ms,
    }
}

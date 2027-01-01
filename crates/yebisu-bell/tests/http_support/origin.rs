//! An origin small enough to read, with the real desk: it decides answers as
//! the program does, and hands them to nobody. Of its lines in the record it
//! writes only the one for each press it receives.

use super::Record;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell::{
    Error,
    hub::{Hub, HubRecord},
    origin::{Changes, Input, OriginEvent, OriginHandle, OriginRequest, Roster, Screen},
};
use yebisu_bell_core::{
    answer::Answer,
    ask::{Ask, Stamp},
    card::{Card, Choice, Effect, Kind, Part, Reply},
    desk::{Closed, Commit, Decision, Desk, HandOver, Outcome},
    fleet::{Agent, AgentState},
    id::{Epoch, HostId, QuestionId},
    record::Event,
    trust::Level,
};

pub const EVIDENCE: &str = "git push origin main\n\"quoted\"";

/// A question for a tool call: `c1` allows it, `c2` denies it.
pub fn ask(host: HostId, number: u8, body: &str) -> Card {
    let choice = |id: &str, label: &str, effect, need| Choice {
        id: id.to_owned(),
        label: label.to_owned(),
        effect,
        need,
    };
    Ask {
        agent: "claude".to_owned(),
        place: "yebisu".to_owned(),
        kind: Kind::Approval,
        title: "Bash".to_owned(),
        body: body.to_owned(),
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
        evidence: EVIDENCE.to_owned(),
    }
    .into_card(Stamp {
        question: QuestionId::from_bytes([number; 16]),
        host,
        host_name: "pro-dev",
        asked_ms: 1_000 + u64::from(number),
        expires_ms: 10_000_000,
    })
    .unwrap()
}

pub fn agent(id: &str) -> Agent {
    Agent {
        id: id.to_owned(),
        name: "claude".to_owned(),
        place: "yebisu".to_owned(),
        state: AgentState::Working,
        since_ms: 1,
        questions: Vec::new(),
        terminal: true,
    }
}

/// What reached an agent, and what this origin does instead of answering.
#[derive(Default)]
pub struct Seen {
    pub committed: Vec<Commit>,
    pub typed: Vec<(String, Input)>,
    pub changes: Changes,
    /// Hold every hand-over this long.
    pub hand_over: Duration,
}

pub struct Origin {
    pub host: HostId,
    pub events: mpsc::Sender<OriginEvent>,
    pub seen: Arc<Mutex<Seen>>,
    /// This host's own record. The hub's origin shares the one of the hub.
    pub record: Arc<Record>,
    desk: Arc<Mutex<Desk>>,
}

impl Origin {
    pub async fn attach(hub: &Hub, host: HostId, name: &str, roster: Roster) -> Self {
        Self::recording(hub, host, name, roster, Arc::default()).await
    }

    pub async fn recording(
        hub: &Hub,
        host: HostId,
        name: &str,
        roster: Roster,
        record: Arc<Record>,
    ) -> Self {
        let (handle, requests) = OriginHandle::new(host);
        let (events, receiver) = mpsc::channel(64);
        hub.attach(handle, receiver).unwrap();
        let origin = Self {
            host,
            events,
            seen: Arc::default(),
            record,
            desk: Arc::default(),
        };
        origin
            .events
            .send(OriginEvent::Snapshot {
                name: name.to_owned(),
                epoch: Epoch::from_bytes([1; 16]),
                cards: Vec::new(),
                agents: vec![agent("a1")],
            })
            .await
            .unwrap();
        tokio::spawn(serve(
            requests,
            roster,
            origin.desk.clone(),
            origin.seen.clone(),
            origin.record.clone(),
            origin.events.clone().downgrade(),
        ));
        origin
    }

    pub async fn ask(&self, number: u8, body: &str) -> Card {
        let card = ask(self.host, number, body);
        self.desk
            .lock()
            .unwrap()
            .open(card.clone(), u64::MAX)
            .unwrap();
        let asked = OriginEvent::asked(card.clone());
        self.events.send(asked).await.unwrap();
        card
    }

    pub async fn close(&self, card: &Card, reason: Closed) {
        self.desk.lock().unwrap().close(&card.question, reason);
        let closed = OriginEvent::Closed {
            question: card.question,
            reason,
            by: None,
            started: false,
        };
        self.events.send(closed).await.unwrap();
    }
}

async fn serve(
    mut requests: mpsc::Receiver<OriginRequest>,
    roster: Roster,
    desk: Arc<Mutex<Desk>>,
    seen: Arc<Mutex<Seen>>,
    record: Arc<Record>,
    events: mpsc::WeakSender<OriginEvent>,
) {
    let mut recorded = HashSet::new();
    while let Some(request) = requests.recv().await {
        match request {
            OriginRequest::Answer { answer, reply } => {
                let decision = {
                    let roster = roster.borrow();
                    desk.lock()
                        .unwrap()
                        .decide(&answer, roster.get(&answer.device), 0)
                };
                let stranger = Decision::Final(Outcome::Unauthorized);
                if decision != stranger && recorded.insert((answer.device, answer.request)) {
                    let _ = record.write(vec![received(&answer)]).await;
                }
                match decision {
                    Decision::Final(outcome) => drop(reply.send(outcome)),
                    Decision::InProgress => drop(reply),
                    Decision::Commit(commit) => {
                        let hold = seen.lock().unwrap().hand_over;
                        tokio::time::sleep(hold).await;
                        hand_over(&desk, &seen, &events, commit, reply).await;
                    }
                }
            }
            OriginRequest::Evidence { reply, .. } => drop(reply.send(Ok(EVIDENCE.to_owned()))),
            OriginRequest::Changes { reply, .. } => {
                let changes = seen.lock().unwrap().changes.clone();
                drop(reply.send(Ok(changes)));
            }
            OriginRequest::Screen { agent, reply, .. } => {
                let screen = if agent == "gone" {
                    Err(Error::NotFound("agent"))
                } else {
                    Ok(Screen {
                        rev: 3,
                        columns: 80,
                        rows: vec![Vec::new()],
                        cut: false,
                    })
                };
                drop(reply.send(screen));
            }
            OriginRequest::Input {
                device: _,
                agent,
                input,
                reply,
            } => {
                seen.lock().unwrap().typed.push((agent, input));
                drop(reply.send(Ok(())));
            }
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

async fn hand_over(
    desk: &Mutex<Desk>,
    seen: &Mutex<Seen>,
    events: &mpsc::WeakSender<OriginEvent>,
    commit: Commit,
    reply: oneshot::Sender<Outcome>,
) {
    let (question, by) = (commit.question, (commit.device, commit.request));
    seen.lock().unwrap().committed.push(commit);
    let outcome = desk.lock().unwrap().settle(&question, HandOver::Applied);
    if let Some(events) = events.upgrade() {
        let closed = OriginEvent::Closed {
            question,
            reason: Closed::Answered,
            by: Some(by),
            started: false,
        };
        let _ = events.send(closed).await;
    }
    let _ = reply.send(outcome.unwrap());
}

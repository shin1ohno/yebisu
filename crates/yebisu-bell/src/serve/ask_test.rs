//! The harmless question of `yebisu-bell ask-test`. It takes the whole way of a
//! real one: the desk, the record, Apple, the devices, the answer and back. Only
//! its source is marked, and the report leaves that source out.

use crate::{
    Error, Result,
    clock::SharedClock,
    paths::StateDir,
    record::{self, Item},
    source::{Channel, Episode, HandOff, SourceEvent, SourceName},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::timeout,
};
use yebisu_bell_core::{
    ask::Ask,
    card::{Card, Choice, Effect, Kind, Part, Reply},
    desk::HandOver,
    id::{DeviceId, QuestionId},
    record::{Event, PushPurpose, PushStatus, Seen},
    trust::Level,
};

/// How the devices name the one who asks.
const AGENT: &str = "yebisu-bell";
/// Nobody tests for longer, and the notice should not stay for a day.
const LIFETIME_MS: u64 = 5 * 60 * 1_000;
/// The origin opens a question at once, unless its disk hangs.
const OPENS: Duration = Duration::from_secs(10);
/// Receipts come a little later than the answer they belong to.
const RECEIPTS: Duration = Duration::from_secs(2);

/// How the test question ended, on this host's clock and since it was asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub question: QuestionId,
    /// `None` when nobody answered.
    pub answered: Option<Answered>,
    pub devices: Vec<Trace>,
    /// On a satellite: the hub that told the devices. Only its record says how.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub device: DeviceId,
    /// The choice that was pressed: `allow` or `deny`.
    pub choice: String,
    pub after_ms: u64,
}

/// What became of the notice on one device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace {
    pub device: String,
    /// Apple's word about the last attempt, and when it came.
    pub apple: Option<PushStatus>,
    pub reason: Option<String>,
    pub apple_after_ms: Option<u64>,
    /// When the device says that the notice arrived. `None` can also mean that
    /// the device has not reported it yet.
    pub arrived_after_ms: Option<i64>,
}

/// An asked test question. Dropping it withdraws the question.
pub(crate) struct Asked {
    pub(crate) question: QuestionId,
    asked_mono_ms: u64,
    answer: oneshot::Receiver<HandOff>,
}

/// What a test needs of the running program.
pub(super) struct Tester<'a> {
    pub(super) state: &'a StateDir,
    pub(super) clock: &'a SharedClock,
    pub(super) sources: &'a mpsc::Sender<SourceEvent>,
}

/// The test question among the open ones, as soon as it is there.
pub(super) async fn opened<T>(
    mut state: watch::Receiver<T>,
    cards: impl Fn(&T) -> &[Card],
) -> Result<QuestionId> {
    let test = |state: &T| {
        let card = cards(state).iter().find(|card| card.agent == AGENT)?;
        Some(card.question)
    };
    let state = state.wait_for(|state| test(state).is_some()).await;
    let state = state.map_err(|_| Error::Stopped("the hub"))?;
    test(&state).ok_or(Error::Undecided)
}

impl Tester<'_> {
    /// Asks. One test at a time, which the caller sees to. `opened` resolves
    /// when the question is open.
    pub(super) async fn ask(
        &self,
        opened: impl Future<Output = Result<QuestionId>>,
    ) -> Result<Asked> {
        let (channel, answer) = oneshot::channel();
        let asked_mono_ms = self.clock.mono_ms();
        let event = SourceEvent::Asked {
            source: SourceName::AskTest,
            // The clock never gives a number twice to tests that follow each other.
            episode: Episode(asked_mono_ms),
            agent: None,
            ask: Box::new(ask()),
            channel: Channel::Once(channel),
            seen_mono_ms: asked_mono_ms,
            lifetime_ms: LIFETIME_MS,
            attended: false,
            repeats: None,
        };
        let stopped = |_| Error::Stopped("the origin");
        self.sources.send(event).await.map_err(stopped)?;
        let question = timeout(OPENS, opened)
            .await
            .map_err(|_| Error::Undecided)??;
        Ok(Asked {
            question,
            asked_mono_ms,
            answer,
        })
    }

    /// Waits for the answer, then reads from the record how long everything took.
    /// `names` are the devices; `hub` is the one that told them, on a satellite.
    pub(super) async fn over(
        &self,
        asked: Asked,
        names: HashMap<DeviceId, String>,
        hub: Option<String>,
    ) -> Result<Told> {
        let answered = match asked.answer.await {
            Ok(hand_off) if hand_off.right.holds() => {
                let commit = &hand_off.commit;
                let pressed = commit.answers.first().and_then(|part| part.choices.first());
                let answered = Answered {
                    device: commit.device,
                    choice: pressed.cloned().unwrap_or_default(),
                    after_ms: self.clock.mono_ms().saturating_sub(asked.asked_mono_ms),
                };
                // This is the agent, and it has the answer.
                let _ = hand_off.done.send(HandOver::Applied);
                let _ = self
                    .sources
                    .send(SourceEvent::Resumed {
                        source: SourceName::AskTest,
                        episode: Episode(asked.asked_mono_ms),
                        seen_mono_ms: self.clock.mono_ms(),
                    })
                    .await;
                Some(answered)
            }
            // The origin let go of it: it expired, or the program ends. Or the
            // device was removed right after its press.
            Ok(_) | Err(_) => None,
        };
        tokio::time::sleep(RECEIPTS).await;
        let (state, question) = (self.state.clone(), asked.question);
        let traces = tokio::task::spawn_blocking(move || trace(record::read(&state)?, question))
            .await
            .map_err(|_| Error::Stopped("a blocking task"))??;
        let devices = traces
            .into_iter()
            .map(|(device, trace)| Trace {
                device: names
                    .get(&device)
                    .cloned()
                    .unwrap_or_else(|| device.to_string()),
                ..trace
            })
            .collect();
        Ok(Told {
            question,
            answered,
            devices,
            hub,
        })
    }
}

fn ask() -> Ask {
    let choice = |id: &str, label: &str, effect, need| Choice {
        id: id.to_owned(),
        label: label.to_owned(),
        effect,
        need,
    };
    let body = "yebisu-bell ask-test からのテストです。\nどちらを選んでも何も実行されません。";
    Ask {
        agent: AGENT.to_owned(),
        place: "テスト".to_owned(),
        kind: Kind::Approval,
        title: "通知のテスト".to_owned(),
        body: body.to_owned(),
        parts: vec![Part {
            header: String::new(),
            text: "この質問に答えられますか？".to_owned(),
            multi: false,
            custom: false,
            choices: vec![
                choice("allow", "許可", Effect::Allow, Level::Unlocked),
                choice("deny", "拒否", Effect::Deny, Level::Locked),
            ],
        }],
        reply: Reply::None,
        evidence: body.to_owned(),
    }
}

/// Follows one question through the record. Blocks on the disk.
fn trace(
    lines: impl Iterator<Item = Result<Item>>,
    question: QuestionId,
) -> Result<Vec<(DeviceId, Trace)>> {
    let mut asked = None;
    let mut pushes = HashMap::new();
    let mut traces: Vec<(DeviceId, Trace)> = Vec::new();
    for item in lines {
        let Item::Line(line) = item? else { continue };
        let wall = |ms: u64| i64::try_from(ms).unwrap_or(i64::MAX);
        match line.event {
            Event::Wait { question: of, .. } if of == question => asked = Some(line.at_ms),
            Event::PushSent {
                push,
                question: Some(of),
                device,
                purpose: PushPurpose::Ask,
                ..
            } if of == question => {
                pushes.insert(push, device);
                if !traces.iter().any(|(known, _)| *known == device) {
                    traces.push((device, Trace::default()));
                }
            }
            Event::PushResult {
                push,
                status,
                reason,
                ..
            } => {
                let trace = of_push(&pushes, &mut traces, push);
                if let (Some(trace), Some(asked)) = (trace, asked) {
                    trace.apple = Some(status);
                    trace.reason = reason;
                    trace.apple_after_ms = Some(line.at_ms.saturating_sub(asked));
                }
            }
            Event::Receipt {
                push,
                seen: Seen::Received,
                device_ms,
                offset_ms,
                ..
            } => {
                let trace = of_push(&pushes, &mut traces, push);
                if let (Some(trace), Some(asked)) = (trace, asked) {
                    let here = wall(device_ms).saturating_add(offset_ms);
                    trace.arrived_after_ms = Some(here.saturating_sub(wall(asked)));
                }
            }
            _ => {}
        }
    }
    Ok(traces)
}

fn of_push<'a>(
    pushes: &HashMap<yebisu_bell_core::id::PushId, DeviceId>,
    traces: &'a mut [(DeviceId, Trace)],
    push: yebisu_bell_core::id::PushId,
) -> Option<&'a mut Trace> {
    let device = pushes.get(&push)?;
    traces
        .iter_mut()
        .find(|(known, _)| known == device)
        .map(|(_, trace)| trace)
}

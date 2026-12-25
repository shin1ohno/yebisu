//! Goes through the questions, leaves out those that were only tests, and
//! fills in one row per question and device.

use super::{
    Excluded, Options,
    classify::{Scene, alerts, class, pushed, settled},
    clock::{At, Claim, Span, place},
    device::Device,
    history::{History, home, proof},
    in_range,
    index::{Index, Note, Question, Wait},
    line::is_test,
    row::{End, Row},
    small,
};
use crate::{
    id::{DeviceId, HostId, QuestionId, RequestId},
    record::{Handed, Proof, Seen},
};
use std::collections::HashSet;

/// The accepted answer of one question.
#[derive(Clone, Debug)]
pub(super) struct Accepted {
    pub surface: String,
    pub pressed: Option<Span>,
    pub decided: Span,
    /// With what the agent said later, if it did.
    pub handed: Option<Handed>,
    pub resumed: Option<Span>,
}

/// How the hand-over of an accepted press ended.
struct Given {
    after: Span,
    result: Handed,
    proof: Option<Proof>,
    /// When the agent was seen working again because of it.
    resumed: Option<Span>,
}

/// One real question in the range, with its rows.
#[derive(Clone, Debug)]
pub(super) struct Case {
    pub end: Option<End>,
    pub accepted: Option<Accepted>,
    pub rows: Vec<Row>,
}

#[derive(Debug, Default)]
pub(super) struct Judged {
    pub cases: Vec<Case>,
    pub excluded: Excluded,
    pub excluded_questions: HashSet<QuestionId>,
}

pub(super) fn judge(index: &Index<'_>, options: &Options) -> Judged {
    let judge = Judge {
        history: History::new(index),
    };
    let mut judged = Judged::default();
    let mut waits: Vec<_> = index
        .questions
        .iter()
        .filter_map(|(id, question)| Some((*id, question, question.wait.as_ref()?)))
        .collect();
    waits.sort_by_key(|(id, _, wait)| (wait.at.wall - wait.lead_ms, *id));
    for (id, question, wait) in waits {
        let trial = judge.history.in_trial(question, wait);
        let left_out = !options.include_tests && (trial || is_test(wait.agent, wait.source));
        if left_out {
            judged.excluded_questions.insert(id);
        }
        let asked_ms = u64::try_from(wait.at.wall - wait.lead_ms).unwrap_or(0);
        if !in_range(options, asked_ms) {
            continue;
        }
        if !left_out {
            judged.cases.push(judge.case(id, question, wait));
        } else if trial {
            judged.excluded.trial += 1;
        } else {
            judged.excluded.test += 1;
        }
    }
    judged
}

struct Judge<'i, 'a> {
    history: History<'i, 'a>,
}

impl Judge<'_, '_> {
    fn case(&self, id: QuestionId, question: &Question<'_>, wait: &Wait<'_>) -> Case {
        let scene = Scene {
            id,
            question,
            wait,
            end: self.history.end(question, wait),
            at_hub: self.history.at_hub(question, wait),
        };
        let devices = self.history.index.devices.iter();
        let rows = devices
            .filter(|(_, known)| known.has_notices())
            .filter_map(|(device, known)| {
                let revoked = known.pairing(scene.at_hub)?;
                Some(self.row(&scene, *device, known, revoked))
            })
            .collect();
        Case {
            end: scene.end.map(|(end, _)| end),
            accepted: self.accepted(question, wait),
            rows,
        }
    }

    fn accepted(&self, question: &Question<'_>, wait: &Wait<'_>) -> Option<Accepted> {
        let (at, device, request) = home(&question.committed, wait, |(at, ..)| (true, at))?;
        let given = self.given(question, wait, *request);
        let received = question
            .received
            .iter()
            .find(|press| press.request == *request && press.device == *device);
        Some(Accepted {
            surface: received.map_or("unknown", |press| press.surface).to_owned(),
            pressed: self.press(question, wait, *device, *request),
            decided: self.history.to(wait, at),
            handed: given.as_ref().map(|given| given.result.with(given.proof)),
            resumed: given.and_then(|given| given.resumed),
        })
    }

    fn given(&self, question: &Question<'_>, wait: &Wait<'_>, request: RequestId) -> Option<Given> {
        let handed = home(&question.handed, wait, |(at, held, _)| {
            (*held == request, at)
        });
        let (at, _, result) = handed?;
        let proof = proof(question, wait, request);
        let because = matches!(result.with(proof), Handed::Applied | Handed::Started);
        let resumed = home(&question.resumed, wait, |(at, _)| (because, at));
        Some(Given {
            after: self.history.to(wait, at),
            result: *result,
            proof,
            resumed: resumed
                .map(|(at, lead_ms)| self.history.to(wait, at).later_by(-lead_ms).not_negative()),
        })
    }

    /// When the person pressed. The signed envelope says it for each press;
    /// the receipt only for the first one.
    fn press(
        &self,
        question: &Question<'_>,
        wait: &Wait<'_>,
        device: DeviceId,
        request: RequestId,
    ) -> Option<Span> {
        let index = self.history.index;
        let note = noted(question, device, Seen::Pressed);
        let envelope = question.received.iter().find(|press| {
            press.request == request && press.device == device && index.hub == Some(press.at.record)
        });
        let (claim, at): (Claim, &At) = match (envelope, note) {
            (Some(press), Some(note)) => (note.claim.moved(press.sent_ms, 0), &press.at),
            (Some(press), None) => {
                let known = index.devices.get(&device)?;
                (known.claim_near(&press.at, press.sent_ms)?, &press.at)
            }
            (None, Some(note)) => (note.claim, &note.at),
            (None, None) => return None,
        };
        self.placed(wait, &claim, at)
    }

    /// A moment the device noted after the wait began and before `at`. Nobody
    /// sees or answers a question before it is asked.
    fn placed(&self, wait: &Wait<'_>, claim: &Claim, at: &At) -> Option<Span> {
        let until = self.history.to(wait, at);
        let placed = place(claim, at.wall, Span::exact(0), until);
        (!placed.conflict).then_some(placed.span)
    }

    fn row(
        &self,
        scene: &Scene<'_, '_>,
        device: DeviceId,
        known: &Device,
        revoked: Option<usize>,
    ) -> Row {
        let Scene { question, wait, .. } = *scene;
        let pushed = pushed(&self.history, scene, device);
        let alerts = alerts(&self.history, scene, device);
        let opened = alerts.iter().find(|alert| alert.opened);
        let first = opened.or_else(|| alerts.first());
        let (class, reason) = class(&self.history, scene, device, revoked, &pushed, &alerts);
        let shown = noted(question, device, Seen::Shown)
            .and_then(|note| self.placed(wait, &note.claim, &note.at));
        let mut row = Row {
            question: scene.id,
            asked_ms: wait.at.wall - wait.lead_ms,
            host: wait.host,
            host_name: self.host_name(wait.host),
            agent: wait.agent.to_owned(),
            source: wait.source.to_owned(),
            kind: wait.kind.to_owned(),
            answerable: wait.answerable,
            device,
            device_kind: known.kind.clone(),
            sent: pushed.sent,
            pushes: pushed.count,
            received: small(alerts.len()),
            apple: pushed.apple,
            push_reason: pushed.reason.clone(),
            notice: opened.map(|alert| alert.span),
            clock_conflict: first.is_some_and(|alert| alert.conflict),
            reported: first.map(|alert| alert.reported),
            shown,
            pressed: None,
            answer_received: None,
            decided: None,
            outcome: None,
            surface: None,
            handed_over: None,
            handed: None,
            proved: None,
            resumed: None,
            ended: scene.end.map(|(end, _)| end),
            class,
            reason,
            // A removed device reports nothing any more.
            settled: revoked.is_some() || settled(&pushed, class, known),
        };
        self.answer(scene, device, &mut row);
        row
    }

    /// Fills in what this device answered: the accepted press if there is one,
    /// else its last.
    fn answer(&self, scene: &Scene<'_, '_>, device: DeviceId, row: &mut Row) {
        let Scene { question, wait, .. } = *scene;
        let committed = question.committed.iter().find(|(_, by, _)| *by == device);
        let mut decided = question.decided.iter().filter(|(_, by, ..)| *by == device);
        let received = question
            .received
            .iter()
            .filter(|press| press.device == device);
        let request = committed
            .map(|(_, _, request)| *request)
            .or_else(|| decided.next_back().map(|(_, _, request, _)| *request))
            .or_else(|| received.clone().next_back().map(|press| press.request));
        let Some(request) = request else {
            row.pressed = noted(question, device, Seen::Pressed)
                .and_then(|note| self.placed(wait, &note.claim, &note.at));
            return;
        };
        row.pressed = self.press(question, wait, device, request);
        if let Some(press) = received.clone().find(|press| press.request == request) {
            row.answer_received = Some(self.history.to(wait, &press.at));
            row.surface = Some(press.surface.to_owned());
        }
        let decision = home(&question.decided, wait, |(at, by, held, _)| {
            (*by == device && *held == request, at)
        });
        row.outcome = decision.map(|(.., outcome)| *outcome);
        let decided = committed.map(|(at, ..)| at).or(decision.map(|(at, ..)| at));
        row.decided = decided.map(|at| self.history.to(wait, at));
        if committed.is_some() {
            let given = self.given(question, wait, request);
            row.handed_over = given.as_ref().map(|given| given.after);
            row.handed = given.as_ref().map(|given| given.result);
            row.proved = given.as_ref().and_then(|given| given.proof);
            row.resumed = given.and_then(|given| given.resumed);
        }
    }

    fn host_name(&self, host: HostId) -> String {
        let index = self.history.index;
        let record = index.hosts.iter().position(|held| *held == Some(host));
        record
            .map(|record| index.records[record].name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| short(&host))
    }
}

fn noted<'q>(question: &'q Question<'_>, device: DeviceId, seen: Seen) -> Option<&'q Note> {
    question
        .notes
        .iter()
        .find(|note| note.device == device && note.seen == seen)
}

pub(super) fn short(id: &impl ToString) -> String {
    id.to_string().chars().take(8).collect()
}

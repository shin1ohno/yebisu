//! The class of one question on one device. The order of the rules here is the
//! order in docs/bell-report.md.

use super::{
    LIMIT_MS,
    clock::{At, Span, place},
    device::Device,
    history::History,
    index::{Note, Question, Wait},
    input::REPLACES,
    row::{Class, End, Ended, Reason},
};
use crate::{
    id::{DeviceId, PushId, QuestionId},
    record::{PushPurpose, PushStatus, Seen},
};
use std::collections::HashSet;

/// The question a row is made for.
pub(super) struct Scene<'s, 'a> {
    pub id: QuestionId,
    pub question: &'s Question<'a>,
    pub wait: &'s Wait<'a>,
    pub end: Option<(End, At)>,
    /// How many lines the hub's record had when the wait began, at least and at
    /// most.
    pub at_hub: (usize, usize),
}

/// What the hub sent to one device to ask one question.
#[derive(Default)]
pub(super) struct Pushed {
    pub count: u32,
    pub sent: Option<Span>,
    pub apple: Option<PushStatus>,
    /// Apple's word for it, or why the hub sent nothing.
    pub reason: Option<String>,
    /// The hub noted that it could not send any, and not because the question
    /// had ended.
    barred: bool,
    /// The hub had a push for this device, sent or not.
    planned: bool,
    /// Apple's first answer about any of them.
    answered: Option<At>,
    /// The last attempts of pushes that may have reached the device although no
    /// receipt says so.
    awaited: Vec<At>,
}

/// One time the device alerted.
pub(super) struct Alert {
    pub span: Span,
    pub reported: Span,
    pub opened: bool,
    pub conflict: bool,
}

pub(super) fn pushed(history: &History<'_, '_>, scene: &Scene<'_, '_>, device: DeviceId) -> Pushed {
    let mut pushed = Pushed::default();
    let reported: HashSet<PushId> = received(scene, device).map(|note| note.push).collect();
    for id in &scene.question.asks {
        let push = history.index.pushes.get(id);
        let Some(push) = push.filter(|push| push.device == device) else {
            continue;
        };
        pushed.planned = true;
        let mut results = push
            .results
            .iter()
            .filter(|(_, status, _)| *status != PushStatus::Skipped)
            .peekable();
        if push.sent.is_empty() || (!push.results.is_empty() && results.peek().is_none()) {
            // It never left the hub, or the question ended at the last moment.
            if pushed.count == 0
                && let Some((status, reason)) = push.kept
            {
                pushed.barred = status != PushStatus::Skipped;
                pushed.reason = reason.map(str::to_owned);
            }
            continue;
        }
        if pushed.count == 0 {
            (pushed.barred, pushed.reason) = (false, None);
            pushed.sent = push.sent.first().map(|at| history.to(scene.wait, at));
        }
        pushed.count += 1;
        // Without an answer, or with one that says yes, Apple may have it.
        let out = push.results.len() < push.sent.len()
            || results.clone().any(|(_, status, _)| {
                matches!(status, PushStatus::Accepted | PushStatus::Unreachable)
            });
        if out && !reported.contains(id) {
            pushed.awaited.extend(push.sent.last());
        }
        for (at, status, reason) in results {
            // The second push can be answered before the first.
            let earlier = |held: &At| at.position < held.position;
            if pushed.answered.as_ref().is_none_or(earlier) {
                pushed.answered = Some(*at);
            }
            if pushed.apple != Some(PushStatus::Accepted) {
                pushed.apple = Some(*status);
                pushed.reason = reason.map(str::to_owned);
            }
        }
    }
    pushed
}

/// Every alert of the device for this question, earliest first. A receipt that
/// was sent again counts once, with its best clock.
pub(super) fn alerts(
    history: &History<'_, '_>,
    scene: &Scene<'_, '_>,
    device: DeviceId,
) -> Vec<Alert> {
    let mut notes: Vec<&Note> = received(scene, device)
        .filter(|note| note.purpose == Some(PushPurpose::Ask))
        .collect();
    let key = |note: &Note| (note.push, note.claim.device_ms);
    notes.sort_by_key(|note| (key(note), note.claim.error_at(note.at.wall)));
    notes.dedup_by_key(|note| key(note));
    let alert = |note: &Note| {
        let sent = history
            .index
            .pushes
            .get(&note.push)
            .and_then(|push| push.sent.first())
            .map_or(Span::exact(0), |at| history.to(scene.wait, at));
        let reported = history.to(scene.wait, &note.at);
        let placed = place(&note.claim, note.at.wall, sent, reported);
        Alert {
            span: placed.span,
            reported,
            opened: note.opened,
            conflict: placed.conflict,
        }
    };
    let mut alerts: Vec<Alert> = notes.into_iter().map(alert).collect();
    alerts.sort_by_key(|alert| alert.span.ms);
    alerts
}

fn received<'s>(
    scene: &Scene<'s, '_>,
    device: DeviceId,
) -> impl Iterator<Item = &'s Note> + Clone + use<'s> {
    scene
        .question
        .notes
        .iter()
        .filter(move |note| note.device == device && note.seen == Seen::Received)
}

pub(super) fn class(
    history: &History<'_, '_>,
    scene: &Scene<'_, '_>,
    device: DeviceId,
    revoked: Option<usize>,
    pushed: &Pushed,
    alerts: &[Alert],
) -> (Class, Option<Reason>) {
    if alerts.len() > 1 {
        return (Class::Twice, None);
    }
    if let Some(alert) = alerts.first() {
        return if !alert.opened {
            (Class::Never, Some(Reason::NotOpened))
        } else if alert.span.high_ms <= LIMIT_MS {
            (Class::Arrived, None)
        } else if alert.span.low_ms > LIMIT_MS {
            (Class::Late, None)
        } else {
            (Class::Uncertain, Some(Reason::Clock))
        };
    }
    if received(scene, device).any(|note| note.purpose.is_none()) {
        return (Class::Uncertain, Some(Reason::PushLineMissing));
    }
    let told_gone = received(scene, device).any(|note| note.purpose == Some(PushPurpose::Gone));
    if let Some(reason) = not_needed(history, scene, revoked, pushed, told_gone) {
        return (Class::NotNeeded, Some(reason));
    }
    let reason = match why_never(history, scene, pushed, told_gone) {
        // The device was there, whatever became of the notice.
        Reason::AcceptedByApple if used(scene, device) => Reason::NoAlertReceipt,
        reason => reason,
    };
    (Class::Never, Some(reason))
}

/// Whether the device displayed the question or the person answered it there.
fn used(scene: &Scene<'_, '_>, device: DeviceId) -> bool {
    let shown = scene.question.notes.iter().any(|note| {
        note.device == device
            && note.purpose != Some(PushPurpose::Gone)
            && matches!(note.seen, Seen::Shown | Seen::Pressed)
    });
    shown
        || scene
            .question
            .received
            .iter()
            .any(|press| press.device == device)
}

/// Nothing was missed when the question ended by itself before a notice was
/// due, and Apple had not said anything about a push by then. If Apple had, the
/// notice was on its way or refused, and its absence counts. It also counts
/// when no push could have come at all: a quick owner does not mend the way.
fn not_needed(
    history: &History<'_, '_>,
    scene: &Scene<'_, '_>,
    revoked: Option<usize>,
    pushed: &Pushed,
    told_gone: bool,
) -> Option<Reason> {
    if let (Some(hub), Some(revoked)) = (history.index.hub, revoked) {
        let line = &history.index.records[hub].lines[revoked];
        let at = At::new(hub, revoked, line);
        if history.to(scene.wait, &at).high_ms <= LIMIT_MS {
            return Some(Reason::DeviceRevoked);
        }
    }
    if pushed.count == 0 && pushed.reason.as_deref() == Some(REPLACES) {
        return Some(Reason::Replaces);
    }
    let (end, at) = scene.end.as_ref()?;
    if end.by.is_ours() || end.after.high_ms > LIMIT_MS {
        return None;
    }
    let cut_off = || {
        let why = history.why_not_sent(scene.wait, scene.at_hub.0);
        matches!(why, Reason::HubDown | Reason::LinkDown)
    };
    if pushed.barred || (!pushed.planned && cut_off()) {
        return None;
    }
    let answered_first = pushed.answered.is_some_and(|answered| {
        if answered.record == at.record {
            answered.position < at.position
        } else {
            history.to(scene.wait, &answered).low_ms < end.after.high_ms
        }
    });
    if !answered_first {
        Some(Reason::EndedBeforeSent)
    } else if told_gone {
        Some(Reason::EndedOnTheWay)
    } else {
        None
    }
}

fn why_never(
    history: &History<'_, '_>,
    scene: &Scene<'_, '_>,
    pushed: &Pushed,
    told_gone: bool,
) -> Reason {
    if told_gone {
        return Reason::OnlyGone;
    }
    match pushed.apple {
        Some(PushStatus::Accepted) => return Reason::AcceptedByApple,
        Some(PushStatus::Gone | PushStatus::Limited | PushStatus::Rejected) => {
            return Reason::RefusedByApple;
        }
        Some(PushStatus::Unreachable) => return Reason::AppleUnreachable,
        Some(PushStatus::Skipped) | None => {}
    }
    if pushed.barred {
        return Reason::NotSent;
    }
    let end = scene.end.filter(|(end, _)| end.after.low_ms <= LIMIT_MS);
    match end.map(|(end, _)| end.by) {
        Some(Ended::Program) => Reason::ProgramStopped,
        Some(Ended::NoRoom) => Reason::NoRoom,
        _ if pushed.count > 0 => Reason::NoResult,
        _ => history.why_not_sent(scene.wait, scene.at_hub.0),
    }
}

/// Whether no receipt can change the class any more. One can while a push that
/// may have reached the device has none, unless the device has since reported
/// something later. Two alerts stay two alerts.
pub(super) fn settled(pushed: &Pushed, class: Class, known: &Device) -> bool {
    class == Class::Twice
        || pushed
            .awaited
            .iter()
            .all(|sent| known.heard_after(sent.position, sent.wall + LIMIT_MS))
}

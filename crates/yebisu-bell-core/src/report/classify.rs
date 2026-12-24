//! The class of one question on one device. The order of the rules here is the
//! order in docs/bell-report.md.

use super::{
    LIMIT_MS,
    clock::{At, Span, place},
    device::Device,
    history::History,
    index::{Note, Question, Wait},
    row::{Class, End, Ended, Reason},
};
use crate::{
    id::{DeviceId, QuestionId},
    record::{PushPurpose, PushStatus, Seen},
};

/// The question a row is made for.
pub(super) struct Scene<'s, 'a> {
    pub id: QuestionId,
    pub question: &'s Question<'a>,
    pub wait: &'s Wait<'a>,
    pub end: Option<(End, At)>,
    /// How many lines the hub's record had when the wait began.
    pub position: usize,
}

/// What the hub sent to one device to ask one question.
#[derive(Default)]
pub(super) struct Pushed {
    pub count: u32,
    pub sent: Option<Span>,
    pub apple: Option<PushStatus>,
    /// Apple's word for it, or why the hub sent nothing.
    pub reason: Option<String>,
    /// Apple's first answer about any of them.
    answered: Option<At>,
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
    for id in &scene.question.asks {
        let push = history.index.pushes.get(id);
        let Some(push) = push.filter(|push| push.device == device) else {
            continue;
        };
        let mut results = push
            .results
            .iter()
            .filter(|(_, status, _)| *status != PushStatus::Skipped)
            .peekable();
        if push.sent.is_empty() || (!push.results.is_empty() && results.peek().is_none()) {
            // It never left the hub, or the question ended at the last moment.
            if pushed.count == 0 {
                pushed.reason = push.kept.map(str::to_owned);
            }
            continue;
        }
        if pushed.count == 0 {
            pushed.reason = None;
            pushed.sent = push.sent.first().map(|at| history.to(scene.wait, at));
        }
        pushed.count += 1;
        for (at, status, reason) in results {
            pushed.answered.get_or_insert(*at);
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
    let reason = why_never(history, scene, pushed, told_gone);
    (Class::Never, Some(reason))
}

/// Nothing was missed when the question ended by itself before a notice was
/// due, and Apple had not said anything about a push by then. If Apple had, the
/// notice was on its way or refused, and its absence counts.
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
    let (end, at) = scene.end.as_ref()?;
    if end.by == Ended::Program || end.after.high_ms > LIMIT_MS {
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
    let gave_up = scene
        .end
        .is_some_and(|(end, _)| end.by == Ended::Program && end.after.low_ms <= LIMIT_MS);
    if gave_up {
        Reason::ProgramStopped
    } else if pushed.count > 0 {
        Reason::NoResult
    } else {
        history.why_not_sent(scene.wait, scene.position)
    }
}

/// A missing receipt is final once the device has reported something later: it
/// keeps what the hub has not acknowledged and sends all of it together. A
/// removed device reports nothing any more; the caller knows that.
pub(super) fn settled(scene: &Scene<'_, '_>, reason: Option<Reason>, known: &Device) -> bool {
    let open = matches!(
        reason,
        Some(Reason::AcceptedByApple | Reason::AppleUnreachable | Reason::NoResult)
    );
    !open || known.heard_ms > scene.wait.at.wall + LIMIT_MS
}

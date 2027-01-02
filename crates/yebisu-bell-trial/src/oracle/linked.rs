//! A schedule with two hosts. Each origin is judged alone, by the same rules as
//! a hub without links, in a view of the evidence that holds only its own
//! questions, answers, starts and record. What is left for this file is what
//! goes over the link: the hub's own words, and its copies of the other record.

use crate::evidence::{Attempt, Evidence, Finding, Life, Line, LinkedFacts, Micros, Span};

use super::facts::{Right, authorised, has_same_number, is_effect, is_same_press, result};

impl Evidence {
    fn there_is(&self, host: &str) -> Option<&LinkedFacts> {
        self.linked.as_ref().filter(|linked| linked.id == host)
    }

    pub fn lives_of(&self, host: &str) -> &[Life] {
        self.there_is(host)
            .map_or(&self.lives, |linked| &linked.lives)
    }

    pub fn record_of(&self, host: &str) -> &[Line] {
        self.there_is(host)
            .map_or(&self.record, |linked| &linked.record)
    }

    pub fn is_there(&self, host: &str) -> bool {
        self.there_is(host).is_some()
    }

    pub fn is_broken(&self, span: Span) -> bool {
        self.breaks.iter().any(|broken| broken.overlaps(span))
    }

    /// One break lasted for all of this time.
    pub fn is_cut_off(&self, from: Micros, to: Micros) -> bool {
        let mut breaks = self.breaks.iter();
        breaks.any(|broken| broken.from <= from && to <= broken.to)
    }
}

/// Somebody asked on the linked host while nobody could see it, and perhaps
/// nobody ever did.
pub fn has_unseen(evidence: &Evidence) -> bool {
    let breaks = match &evidence.linked {
        Some(linked) => &linked.breaks,
        None => &evidence.breaks,
    };
    let mut asks = evidence.asks.iter().filter(|ask| ask.linked);
    asks.any(|ask| {
        let mut episodes = evidence.episodes.iter();
        let waited = Span {
            from: ask.asked,
            to: ask.ended_at.unwrap_or(ask.asked),
        };
        !episodes.any(|episode| episode.question == ask.question)
            && breaks.iter().any(|span| span.overlaps(waited))
    })
}

/// One view for each host that asks questions.
pub fn views(evidence: &Evidence) -> Vec<Evidence> {
    match &evidence.linked {
        None => vec![evidence.clone()],
        Some(linked) => vec![here(evidence, linked), there(evidence, linked)],
    }
}

fn here(evidence: &Evidence, linked: &LinkedFacts) -> Evidence {
    let mut view = evidence.clone();
    view.linked = None;
    keep_asks(&mut view, false);
    view.episodes
        .retain(|episode| episode.card.host != linked.id);
    view.attempts
        .retain(|attempt| attempt.envelope.host != linked.id && !is_number_used(evidence, attempt));
    for device in &mut view.devices {
        device.there = None;
    }
    view
}

fn there(evidence: &Evidence, linked: &LinkedFacts) -> Evidence {
    let mut view = evidence.clone();
    view.linked = None;
    view.is_linked = true;
    view.hub.clone_from(&linked.id);
    view.host_name.clone_from(&linked.name);
    view.lives.clone_from(&linked.lives);
    view.record.clone_from(&linked.record);
    view.breaks.clone_from(&linked.breaks);
    keep_asks(&mut view, true);
    view.episodes
        .retain(|episode| episode.card.host == linked.id);
    (view.pushes, view.receipts) = (Vec::new(), Vec::new());
    view.attempts = heard(evidence, linked, &view.breaks);
    view.devices.retain(|device| device.there.is_some());
    for device in &mut view.devices {
        device.paired = device.there.unwrap_or(device.paired);
    }
    view
}

fn keep_asks(view: &mut Evidence, linked: bool) {
    view.asks.retain(|ask| ask.linked == linked);
    let asks = &view.asks;
    let own = |question: &String| asks.iter().any(|ask| &ask.question == question);
    view.skipped.retain(|skipped| own(&skipped.question));
}

/// The attempts, as the linked host knows them. The hub remembers every result of
/// a press, `unauthorized` included, which the host itself does not. And while the hub cannot reach it,
/// the hub answers in its own words, and later copies of that press get the same
/// again: nobody was told then what the host did.
fn heard(evidence: &Evidence, linked: &LinkedFacts, breaks: &[Span]) -> Vec<Attempt> {
    let mut heard: Vec<Attempt> = Vec::new();
    let mut hubs: Vec<(&Attempt, &str)> = Vec::new();
    let sent = evidence.attempts.iter();
    for attempt in sent.filter(|attempt| attempt.envelope.host == linked.id) {
        let word = result(attempt);
        let again = hubs
            .iter()
            .any(|(earlier, said)| *said == word && is_same_press(earlier, attempt));
        if again || is_number_used(evidence, attempt) {
            continue;
        }
        let is_broken = breaks.iter().any(|span| span.overlaps(attempt.span));
        let is_hubs = is_broken && matches!(word, "unknown" | "host_unreachable" | "");
        // The host itself does not remember that it refused a device.
        if is_hubs || word == "unauthorized" {
            hubs.push((attempt, word));
        }
        if is_hubs && word == "host_unreachable" {
            // It never got there, so nothing on that host may come of it.
            continue;
        }
        let mut attempt_there = attempt.clone();
        if is_hubs {
            (attempt_there.status, attempt_there.verdict) = (0, None);
        }
        heard.push(attempt_there);
    }
    heard
}

/// Refused because the device had used the number for another answer, perhaps to
/// the other host. Only the hub sees both, and it is right.
fn is_number_used(evidence: &Evidence, attempt: &Attempt) -> bool {
    let mut others = evidence.attempts.iter();
    result(attempt) == "malformed"
        && attempt.broken.is_none()
        && others.any(|other| {
            has_same_number(other, attempt)
                && !is_same_press(other, attempt)
                && other.genuine == Some(true)
                && other.span.from < attempt.span.to
        })
}

/// The link and the hub, `there` being the view of the linked host.
pub fn check(evidence: &Evidence, there: &Evidence, findings: &mut Vec<Finding>) {
    refused(evidence, there, findings);
    strangers(evidence, there, findings);
    copies(evidence, there, findings);
}

/// `host_unreachable` promises that the answer was not and will not be applied.
fn refused(evidence: &Evidence, there: &Evidence, findings: &mut Vec<Finding>) {
    let of_there = |attempt: &&Attempt| attempt.envelope.host == there.hub;
    for attempt in evidence.attempts.iter().filter(of_there) {
        if result(attempt) != "host_unreachable" {
            continue;
        }
        let mut lines = there.record.iter();
        let is_committed = lines.any(|line| {
            line.event() == "committed"
                && line.text("request") == attempt.envelope.request
                && line.text("device") == attempt.envelope.device
        });
        let mut others = evidence.attempts.iter();
        let is_told = others.any(|other| {
            is_same_press(other, attempt) && is_effect(result(other)) && result(other) != "unknown"
        });
        if is_committed || is_told {
            findings.push(Finding::wrong(
                "refused_but_applied",
                super::facts::target(evidence, attempt),
                format!("press {} was refused for good, and applied", attempt.press),
            ));
        }
    }
}

/// The hub passes on what a paired device has signed, and writes down that the
/// other host does not know the device. That host itself counts it only.
fn strangers(evidence: &Evidence, there: &Evidence, findings: &mut Vec<Finding>) {
    for attempt in &evidence.attempts {
        let is_passed_on = attempt.envelope.host == there.hub
            && attempt.broken.is_none()
            && result(attempt) == "unauthorized"
            && authorised(evidence, attempt) == Right::Yes;
        if !is_passed_on {
            continue;
        }
        for event in ["answer_received", "answer_decided"] {
            let mut lines = evidence.record.iter();
            let has_line = lines.any(|line| {
                line.event() == event
                    && line.text("request") == attempt.envelope.request
                    && line.text("device") == attempt.envelope.device
                    && (event == "answer_received"
                        || line.fields["outcome"]["result"] == "unauthorized")
            });
            if !has_line {
                let text = format!("the hub has no {event} line (press {})", attempt.press);
                findings.push(Finding::fault("record_missing", None, text));
            }
        }
    }
}

const COPIED: [&str; 4] = ["wait", "resolved", "resumed", "proved"];

/// The hub has each of these lines of the linked host once, with what it says,
/// and none that the host does not have. Commits are none of its business.
fn copies(evidence: &Evidence, there: &Evidence, findings: &mut Vec<Finding>) {
    let name = |id: &str| {
        let mut episodes = there.episodes.iter();
        let known = episodes.find(|episode| episode.id == id);
        known.map(|episode| episode.question.as_str())
    };
    let of = |record: &[Line], event: &str, id: &str| -> Vec<Line> {
        let same = |line: &&Line| line.event() == event && line.text("question") == id;
        record.iter().filter(same).cloned().collect()
    };
    let is_whole = are_together(evidence, there);
    for line in &there.record {
        let (event, id) = (line.event(), line.text("question"));
        if !COPIED.contains(&event) {
            continue;
        }
        let own = of(&evidence.record, event, id);
        let fault = |code: &str, text: String| Finding::fault(code, name(id), text);
        match own.as_slice() {
            [] if is_whole => {
                findings.push(fault(
                    "record_missing",
                    format!("the hub has no {event} line"),
                ));
            }
            [] => {}
            [copy] => {
                let fields = [
                    "host",
                    "agent",
                    "source",
                    "kind",
                    "answerable",
                    "by",
                    "reason",
                    "request",
                    "result",
                ];
                if fields
                    .iter()
                    .any(|field| copy.fields.get(*field) != line.fields.get(*field))
                {
                    let text = format!("the hub's {event} line differs from the host's own");
                    findings.push(fault("record_field", text));
                }
            }
            _ => findings.push(fault("record_twice", format!("the hub has {event} twice"))),
        }
    }
    let is_theirs = |line: &&Line| {
        let id = line.text("question");
        there.episodes.iter().any(|episode| episode.id == id)
    };
    for line in evidence.record.iter().filter(is_theirs) {
        let event = line.event();
        let is_copy = COPIED.contains(&event);
        let is_known = is_copy && !of(&there.record, event, line.text("question")).is_empty();
        if matches!(event, "committed" | "handed_over") || is_copy && !is_known {
            let text = format!("a {event} line of the hub that the host itself does not have");
            findings.push(Finding::fault(
                "record_invented",
                name(line.text("question")),
                text,
            ));
        }
    }
}

/// Both ran and were linked when the runner last waited for the record.
fn are_together(evidence: &Evidence, there: &Evidence) -> bool {
    let settled = |lives: &[Life]| -> Option<Micros> { lives.last()?.settled };
    let (Some(one), Some(two)) = (settled(&evidence.lives), settled(&there.lives)) else {
        return false;
    };
    there
        .breaks
        .iter()
        .all(|span| span.to < one.min(two) || span.from > one.max(two))
}

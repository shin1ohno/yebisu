//! Did every device get told that a question began and ended?

use std::collections::BTreeMap;

use crate::evidence::{DeviceFacts, Episode, Evidence, Finding, Micros, PushFacts, Span};

use super::closing::{Cause, closers, first};
use super::facts::{ask, episode, is_due, life_at};

/// A card of fewer bytes always fits into a push, so a `brief` is out of place.
const SURELY_FITS: usize = 2_200;

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    for episode in &evidence.episodes {
        if !is_due(evidence, episode.seen) {
            continue;
        }
        for name in unpushed(evidence, episode) {
            if !was_unsent(evidence, episode, name) {
                findings.push(Finding::fault(
                    "never_pushed",
                    Some(&episode.question),
                    format!("no push of this question to {name}"),
                ));
            }
        }
    }
    for (question, device) in missing_gone(evidence) {
        findings.push(Finding::fault(
            "no_gone",
            Some(&question),
            format!("{device} still shows a closed question: no gone push"),
        ));
    }
    numbers(evidence, findings);
    revoked(evidence, findings);
    let asked = |push: &&PushFacts| push.brief && push.kind == "ask";
    for push in evidence.pushes.iter().filter(asked) {
        let card = episode(evidence, &push.question).map(|episode| &episode.card);
        let size = card.and_then(|card| serde_json::to_string(card).ok());
        if size.is_some_and(|text| text.len() < SURELY_FITS) {
            findings.push(Finding::fault(
                "push_plain",
                None,
                "a push has only a brief although the card fits",
            ));
        }
    }
}

/// The record says why no push left, and that is true: the question had ended
/// before, or Apple had called this device's last token dead.
fn was_unsent(evidence: &Evidence, episode: &Episode, name: &str) -> bool {
    let Some(device) = evidence.devices.iter().find(|device| device.name == name) else {
        return false;
    };
    let is_dead = evidence
        .pushes
        .iter()
        .any(|push| push.device == name && push.status == 410 && Some(push.at) > device.push_since);
    let of = |event: &'static str, id: &'static str, value: &str| {
        let value = value.to_owned();
        evidence
            .record
            .iter()
            .filter(move |line| line.event() == event && line.text(id) == value)
    };
    of("push_sent", "question", &episode.id)
        .filter(|sent| sent.number("attempt") == Some(0) && sent.text("device") == device.id)
        .flat_map(|sent| of("push_result", "push", sent.text("push")))
        .any(|result| {
            result.text("status") == "skipped" || (is_dead && result.text("reason") == "token_gone")
        })
}

/// A lost phone must not go on hearing. What the program learned after the
/// revocation has no business there at all; of what it knew before, one request
/// per question may have been on its way. One more may follow for each, which takes
/// its place wherever it still waits and has nothing of it: no `brief`.
fn revoked(evidence: &Evidence, findings: &mut Vec<Finding>) {
    for device in &evidence.devices {
        let Some(Span { to: end, .. }) = device.revoked else {
            continue;
        };
        let mut late: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for push in &evidence.pushes {
            if push.device != device.name || push.at <= end {
                continue;
            }
            let is_empty = push.kind == "gone" && !push.brief;
            let (kind, since) = if is_empty {
                let asked = episode(evidence, &push.question)
                    .and_then(|episode| ask(evidence, &episode.question));
                ("farewell", asked.map(|ask| ask.asked))
            } else {
                (push.kind.as_str(), cause(evidence, push))
            };
            let count = late.entry((&push.question, kind)).or_default();
            *count += 1;
            if *count > 1 || since.is_none_or(|since| since > end) {
                findings.push(Finding::fault(
                    "push_to_revoked",
                    None,
                    format!("a push to the revoked {}", push.device),
                ));
            }
        }
    }
}

/// When that happened of which this push tells.
fn cause(evidence: &Evidence, push: &PushFacts) -> Option<Micros> {
    let episode = episode(evidence, &push.question)?;
    if push.kind == "ask" {
        return ask(evidence, &episode.question).map(|ask| ask.asked);
    }
    let closers = closers(evidence, episode);
    first(&closers).iter().map(|closer| closer.span.from).min()
}

/// Devices with a working token that Apple was never asked to tell.
pub fn unpushed<'a>(evidence: &'a Evidence, episode: &'a Episode) -> Vec<&'a str> {
    evidence
        .devices
        .iter()
        .filter(|device| listens(evidence, device, episode))
        .filter(|device| of(evidence, device, episode).next().is_none())
        .map(|device| device.name.as_str())
        .collect()
}

fn of<'a>(
    evidence: &'a Evidence,
    device: &'a DeviceFacts,
    episode: &'a Episode,
) -> impl Iterator<Item = &'a PushFacts> {
    evidence
        .pushes
        .iter()
        .filter(|push| push.device == device.name && push.question == episode.id)
}

/// The device had a working token when the question began.
fn listens(evidence: &Evidence, device: &DeviceFacts, episode: &Episode) -> bool {
    let begun = episode.seen;
    let Some(since) = device.push_since.filter(|since| *since < begun) else {
        return false;
    };
    let dead = evidence.pushes.iter().any(|push| {
        push.device == device.name && push.status == 410 && push.at > since && push.at < begun
    });
    !dead && device.revoked.is_none_or(|revoked| revoked.from > begun)
}

/// Questions that are closed while a device still shows them. The device that
/// gave the answer is told as well.
pub fn missing_gone(evidence: &Evidence) -> Vec<(String, String)> {
    let mut missing = Vec::new();
    let views = super::linked::views(evidence);
    for episode in &evidence.episodes {
        let mut own = views.iter();
        let own = own.find(|view| super::facts::episode(view, &episode.id).is_some());
        let own = own.unwrap_or(evidence);
        let closers = closers(own, episode);
        let first = first(&closers);
        let Some(closer) = first.first() else {
            continue;
        };
        // Notices of an earlier start stay; a press on one is refused.
        let is_told = !matches!(closer.cause, Cause::Stop | Cause::Cut | Cause::Abandoned);
        if !is_told || closer.span.to > last_moment(evidence) || !had_time(evidence, closer.span.to)
        {
            continue;
        }
        // The hub hears of an end on the linked host when the link is back.
        let since = Span {
            from: closer.span.from,
            to: u64::MAX,
        };
        if own.is_broken(since) {
            continue;
        }
        for device in &evidence.devices {
            let mut told = false;
            let mut gone = false;
            for push in of(evidence, device, episode) {
                match push.kind.as_str() {
                    "ask" => told |= push.status == 200,
                    "gone" => gone = true,
                    _ => {}
                }
            }
            let dead = evidence
                .pushes
                .iter()
                .any(|push| push.device == device.name && push.status == 410);
            if told && !gone && !dead && device.revoked.is_none() {
                missing.push((episode.question.clone(), device.name.clone()));
            }
        }
    }
    missing
}

/// The program still runs, or the runner waited before it ended it.
fn had_time(evidence: &Evidence, at: Micros) -> bool {
    let life = evidence.lives.get(life_at(evidence, at));
    life.is_some_and(|life| life.stop.is_none()) || is_due(evidence, at)
}

/// The newest time in the evidence: a lifetime that ends later has not ended.
fn last_moment(evidence: &Evidence) -> Micros {
    let ends = evidence.asks.iter().filter_map(|ask| ask.ended_at);
    let acts = evidence.asks.iter().filter_map(|ask| ask.terminal);
    let replies = evidence.attempts.iter().map(|attempt| attempt.span.to);
    let stops = evidence.lives.iter().filter_map(|life| life.stop);
    ends.chain(acts.map(|(_, span)| span.to).filter(|to| *to != u64::MAX))
        .chain(replies)
        .chain(stops.map(|(_, span)| span.from))
        .max()
        .unwrap_or_default()
}

/// Push numbers belong to one push and device; `seq` counts up per device.
fn numbers(evidence: &Evidence, findings: &mut Vec<Finding>) {
    let mut pushes: BTreeMap<&str, (&str, u64, &str)> = BTreeMap::new();
    let mut seqs: BTreeMap<(&str, u64), &str> = BTreeMap::new();
    for push in evidence.pushes.iter().filter(|push| !push.push.is_empty()) {
        let content = (push.device.as_str(), push.seq, push.question.as_str());
        if *pushes.entry(&push.push).or_insert(content) != content {
            findings.push(Finding::fault(
                "push_number",
                None,
                "one push number was used for two pushes",
            ));
        }
        let key = (push.device.as_str(), push.seq);
        if *seqs.entry(key).or_insert(&push.push) != push.push {
            findings.push(Finding::fault(
                "push_seq",
                None,
                format!("two pushes to {} have the seq {}", push.device, push.seq),
            ));
        }
    }
    for gone in evidence.pushes.iter().filter(|push| push.kind == "gone") {
        let newer = evidence.pushes.iter().any(|ask| {
            ask.kind == "ask"
                && ask.device == gone.device
                && ask.question == gone.question
                && ask.seq >= gone.seq
        });
        if newer {
            findings.push(Finding::fault(
                "push_seq",
                None,
                "a gone push is not newer than its question",
            ));
        }
    } // A restart must not make the numbers fall, or devices would ignore the
    // pushes that follow.
    let mut newest: BTreeMap<&str, (usize, u64, u64)> = BTreeMap::new();
    for push in &evidence.pushes {
        let life = life_at(evidence, push.at);
        let (at, before, now) = newest.entry(&push.device).or_insert((life, 0, 0));
        if *at != life {
            (*at, *before) = (life, *now);
        }
        if push.seq <= *before {
            findings.push(Finding::fault(
                "push_seq",
                None,
                format!("after a restart seq fell for {}", push.device),
            ));
        }
        *now = push.seq.max(*now);
    }
}

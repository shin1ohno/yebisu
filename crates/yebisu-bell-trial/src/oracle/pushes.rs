//! Did every device get told that a question began and ended?

use std::collections::{BTreeMap, BTreeSet};

use crate::evidence::{DeviceFacts, Episode, Evidence, Finding, PushFacts};

use super::closing::{Cause, closers, first};
use super::facts::effects_on;

/// Microseconds that a push may take between the program's decision and Apple.
const ON_ITS_WAY: u64 = 500_000;

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    for episode in &evidence.episodes {
        for device in unpushed(evidence, episode) {
            findings.push(Finding::fault(
                "never_pushed",
                Some(&episode.question),
                format!("no push of this question to {device}"),
            ));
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
    for push in &evidence.pushes {
        let revoked = evidence
            .devices
            .iter()
            .find(|device| device.name == push.device)
            .and_then(|device| device.revoked);
        // What is already on its way to Apple cannot be called back.
        if revoked.is_some_and(|revoked| revoked.to.saturating_add(ON_ITS_WAY) < push.at) {
            findings.push(Finding::fault(
                "push_to_revoked",
                None,
                format!("a push to the revoked {}", push.device),
            ));
        }
    }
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

/// Questions that are closed while a device still shows them, except on the
/// device that gave the answer: whether that one needs a push is left open by
/// the contract.
pub fn missing_gone(evidence: &Evidence) -> Vec<(String, String)> {
    let mut missing = Vec::new();
    for episode in &evidence.episodes {
        let closers = closers(evidence, episode);
        let first = first(&closers);
        let Some(closer) = first.first() else {
            continue;
        };
        if !matches!(
            closer.cause,
            Cause::Device | Cause::Terminal | Cause::Expiry | Cause::Sweep
        ) || closer.span.to > last_moment(evidence)
            || closer.span.from > last_moment(evidence)
            || cut_off(evidence, closer.span.to)
        {
            continue;
        }
        let answered: BTreeSet<&str> = effects_on(evidence, &episode.question)
            .map(|attempt| attempt.device.as_str())
            .collect();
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
            if told
                && !gone
                && !dead
                && device.revoked.is_none()
                && !answered.contains(device.name.as_str())
            {
                missing.push((episode.question.clone(), device.name.clone()));
            }
        }
    }
    missing
}

/// The program ended before it could reasonably tell anyone.
fn cut_off(evidence: &Evidence, closed: u64) -> bool {
    evidence.lives.iter().any(|life| {
        life.stop
            .is_some_and(|(_, stop)| (closed..closed + ON_ITS_WAY).contains(&stop.from))
    })
}

/// The newest time in the evidence: a lifetime that ends later has not ended.
fn last_moment(evidence: &Evidence) -> u64 {
    let ends = evidence.asks.iter().filter_map(|ask| ask.ended_at);
    let stops = evidence
        .lives
        .iter()
        .filter_map(|life| life.stop.map(|(_, span)| span.from));
    ends.chain(stops).max().unwrap_or_default()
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
    }
}

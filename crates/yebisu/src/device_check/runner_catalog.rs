//! What the runner reads out of a gesture besides its acts: which lines and parts
//! it is about, which options it sets, and whether it asks for a relaunch.
use super::acts_run;
use std::collections::BTreeSet;
use yebisu_check::{
    catalog::{Act, Catalog, Claim, Cycle, Gesture, cycle::Ask},
    checks::Check,
};

/// The marker lines that the claims, questions and cues of a gesture name.
pub(super) fn marks(gesture: &Gesture) -> Vec<String> {
    fn gather(value: &serde_json::Value, found: &mut BTreeSet<String>) {
        match value {
            serde_json::Value::Object(parts) => {
                found.extend(
                    parts
                        .get("mark")
                        .and_then(|mark| mark.as_str().map(str::to_owned)),
                );
                // A check of the app alone names them inside its own name.
                let named = parts.get("name").and_then(serde_json::Value::as_str);
                found.extend(named.map(yebisu_check::review::marks).unwrap_or_default());
                let listed = parts.get("marks").and_then(serde_json::Value::as_array);
                let listed = listed.into_iter().flatten();
                found.extend(listed.filter_map(|mark| mark.as_str().map(str::to_owned)));
                parts.values().for_each(|part| gather(part, found));
            }
            serde_json::Value::Array(parts) => {
                parts.iter().for_each(|part| gather(part, found));
            }
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    gather(&serde_json::json!(gesture), &mut found);
    found.into_iter().filter(|mark| !mark.is_empty()).collect()
}

/// The parts that a pattern or a check names.
fn gather(value: &serde_json::Value, found: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::Object(fields) => {
            let named = [
                // keep-sorted start
                "above",
                "below",
                "centred_on",
                "clear_of",
                "ended_off",
                "ended_on",
                "left_of",
                "on",
                "part",
                // keep-sorted end
            ];
            let named = named.iter().filter_map(|key| fields.get(*key)?.as_str());
            found.extend(named.map(str::to_owned));
            fields.values().for_each(|value| gather(value, found));
        }
        serde_json::Value::Array(values) => {
            values.iter().for_each(|value| gather(value, found));
        }
        _ => {}
    }
}

/// What a word of a cycle has the hand touch.
pub(super) fn touched(ask: &Ask) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    gather(&serde_json::json!(ask.hand), &mut found);
    found
}

/// The painted parts that a gesture names, for the card to keep clear of: what its
/// claims and questions are about, what its steps and its cycle ask the hand to touch,
/// and what a hint has a ring around. What fills the window is none: the card lies on it.
pub(super) fn parts(gesture: &Gesture) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    gather(&serde_json::json!(gesture.claims), &mut found);
    gather(&serde_json::json!(gesture.questions), &mut found);
    let done = gesture.steps.iter().filter_map(|step| step.done.as_ref());
    gather(&serde_json::json!(done.collect::<Vec<_>>()), &mut found);
    for ask in gesture.cycle.iter().flat_map(|cycle| &cycle.asks) {
        gather(&serde_json::json!([ask.hand, ask.done]), &mut found);
    }
    let hints = gesture.hints.iter();
    found.extend(hints.filter_map(|hint| hint.at.clone()));
    found.retain(|part| {
        !matches!(
            part.as_str(),
            "terminal" | "window" | "keyboard" | "card" | "last_row"
        ) && !part.starts_with("pane:")
    });
    // What was printed to be touched or selected.
    let checks = gesture.claims.iter().flat_map(Claim::every_check);
    let printed = checks.filter_map(|check| match check {
        Check::Selects { block, .. } => Some(block),
        Check::OnCells { text, .. } => Some(text),
        _ => None,
    });
    let targets = gesture.cycle.iter().flat_map(|cycle| &cycle.targets);
    let printed = printed.chain(targets.map(|target| &target.block));
    found.extend(printed.map(|text| format!("text:{text}")));
    found
}

pub(super) fn set_options(gesture: &Gesture) -> BTreeSet<String> {
    let acts = gesture.acts().filter_map(option);
    let cycle = gesture.cycle.iter().flat_map(Cycle::options);
    acts.chain(cycle).map(str::to_owned).collect()
}

/// The owner's setting that `act` changes.
pub(super) fn option(act: &Act) -> Option<&str> {
    match act {
        Act::Set { option, .. } => Some(option),
        Act::Run { command, .. } => acts_run::sets(command),
        _ => None,
    }
}

/// Whether the gesture asks the owner to start the app again, or on a Mac to close
/// its window and to open it, so that the session goes on by itself afterwards.
pub(super) fn expects_relaunch(gesture: &Gesture) -> bool {
    fn asks(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(fields) => {
                let is = fields.get("is").and_then(|is| is.as_str());
                matches!(is, Some("relaunched" | "reopened")) || fields.values().any(asks)
            }
            serde_json::Value::Array(values) => values.iter().any(asks),
            _ => false,
        }
    }
    serde_json::to_value(gesture).is_ok_and(|gesture| asks(&gesture))
}

/// The practice hosts the session opened up to its running gesture; a
/// relaunched app needs them in the host list before it restores what was
/// open.
pub(super) fn opened_hosts(catalog: &Catalog, index: usize) -> Vec<String> {
    let mut hosts: Vec<String> = catalog
        .gestures
        .iter()
        .take(index + 1)
        .flat_map(Gesture::acts)
        .filter_map(|act| match act {
            Act::Open { host, .. } => Some(host.clone()),
            _ => None,
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

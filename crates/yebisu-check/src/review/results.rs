//! Whether every item of a section got its result. The file is read back, so a
//! result that was never written is missing here. Nothing of this turns "not
//! observed" into a pass: it says that it was written down.
use super::{
    Files, Finding, Found, bad, open, rows,
    scope::{self, Rule, Scope},
};
use crate::{
    event::Event,
    result::{Environment, ItemResult, Kept, Status},
};

/// How iPadOS ends a menu whose place had no text client to go to.
const UNPRODUCED: &str = "switch_left_no_responder";

/// Every item of the section has a dated result, whatever it is.
pub(super) fn complete(files: &Files<'_>, item: &str) -> Finding {
    Finding::of(judge(files, item, false))
}

/// Every one is a pass or a failure: the words of these items ask for an actual
/// result, and "not observed" is none.
pub(super) fn decided(files: &Files<'_>, item: &str) -> Finding {
    Finding::of(judge(files, item, true))
}

fn judge(files: &Files<'_>, item: &str, decided: bool) -> Found {
    let all = scope::all().map_err(|error| Finding::Bad(error.to_string()))?;
    let Some(scope) = all.get(item) else {
        return bad(format!("nobody says what {item} is about"));
    };
    let Some(results) = files.results else {
        return open("there are no results yet");
    };
    let build = &results.build;
    let Some(listed) = scope.on(build.environment) else {
        return bad(format!(
            "results from {} say nothing about a device",
            named(build.environment)
        ));
    };
    if !rows::is_date(&results.started) {
        return bad("the results have no date");
    }
    if [&build.commit, &build.model, &build.os]
        .iter()
        .any(|one| one.is_empty())
    {
        return bad("the results do not name the build, the model and the system");
    }
    let (wanted, unasked) = wanted(files, scope, listed);
    if wanted.is_empty() {
        return open("the session asks for none of them yet");
    }
    let mut counts = [0_usize; 4];
    let (mut missing, mut undecided) = (Vec::new(), Vec::new());
    for name in wanted {
        let Some(found) = results.items.iter().find(|one| one.item == name) else {
            missing.push(name);
            continue;
        };
        reasons(found, scope.rule)?;
        counts[match found.status {
            Status::Pass => 0,
            Status::Fail => 1,
            Status::NotObserved => 2,
            Status::NotPossible => 3,
        }] += 1;
        if decided && matches!(found.status, Status::NotObserved | Status::NotPossible) {
            undecided.push(name);
        }
    }
    match scope.rule {
        Rule::InOrder => in_order(files, results, listed)?,
        Rule::Unproduced => unproduced(files, results, listed)?,
        Rule::None | Rule::Reasons => {}
    }
    for (what, which) in [
        ("have no result yet", &missing),
        ("are neither a pass nor a failure", &undecided),
        ("are asked by no gesture yet", &unasked),
    ] {
        if !which.is_empty() {
            let first: Vec<&str> = which.iter().take(3).copied().collect();
            return open(format!("{} {what}: {}", which.len(), first.join(", ")));
        }
    }
    let [passed, failed, unseen, impossible] = counts;
    Ok(format!(
        "{} items: {passed} passed, {failed} failed, {unseen} not observed, {impossible} not possible",
        counts.iter().sum::<usize>()
    ))
}

fn named(environment: Environment) -> &'static str {
    match environment {
        Environment::Device => "an iPad",
        Environment::Mac => "a Mac",
        Environment::Simulator => "a Simulator",
        Environment::HostTest => "a host test",
        Environment::Browser => "a browser",
    }
}

/// The items that other gestures settle, and those that none asks for. What the
/// asking gesture itself settles has no result before it is over, and what only
/// another session asks for has none here: status.py waits for that one.
fn wanted<'a>(
    files: &Files<'a>,
    scope: &'a Scope,
    listed: &'a [String],
) -> (Vec<&'a str>, Vec<&'a str>) {
    let gestures = files.catalog.gestures.iter();
    let claims =
        gestures.flat_map(|gesture| gesture.claims.iter().map(move |claim| (gesture, claim)));
    let (mut own, mut asked) = (Vec::new(), Vec::new());
    for (gesture, claim) in claims {
        let list = if gesture.id == files.gesture {
            &mut own
        } else {
            &mut asked
        };
        for item in &claim.items {
            if !list.contains(&item.as_str()) {
                list.push(item.as_str());
            }
        }
    }
    if scope.whole_session {
        return (asked, Vec::new());
    }
    let listed = listed.iter().map(String::as_str);
    let others = listed.filter(|item| {
        let here = own.contains(item) || files.catalog.elsewhere.contains(*item);
        asked.contains(item) || !here
    });
    others.partition(|item| asked.contains(item))
}

/// A failure says why, and so does what could not be done.
fn reasons(found: &ItemResult, rule: Rule) -> Result<(), Finding> {
    let needs = match found.status {
        Status::Pass => false,
        Status::Fail | Status::NotPossible => true,
        Status::NotObserved => rule == Rule::Reasons,
    };
    if needs && found.why.is_empty() {
        return bad(format!("{} has no reason", found.item));
    }
    Ok(())
}

/// Each result was there before the next gesture began, and a failure has a
/// picture.
fn in_order(files: &Files<'_>, results: &Kept, listed: &[String]) -> Result<(), Finding> {
    for claim in &results.claims {
        if !claim.items.iter().any(|item| listed.contains(item)) || claim.attempt == 0 {
            continue;
        }
        let (from, to) = claim.events;
        let next = files.events.iter().find(|event| {
            event.seq > from
                && matches!(&event.event, Event::Gesture { id, attempt }
                    if (id, attempt) != (&claim.gesture, &claim.attempt))
        });
        if next.is_some_and(|next| next.seq <= to || next.ms < claim.ms) {
            return bad(format!(
                "the next gesture began before {} had its result",
                claim.gesture
            ));
        }
        // The owner took it while the attempt was on the screen. The app saves
        // none of its own: the sidebar names the owner's hosts.
        let end = next.map_or(u64::MAX, |next| next.seq);
        let pictured = files.events.iter().any(|event| {
            matches!(event.event, Event::Picture { .. }) && (from..end).contains(&event.seq)
        });
        if claim.status == Status::Fail && !pictured {
            return bad(format!("{} failed and has no picture", claim.gesture));
        }
    }
    Ok(())
}

/// What could not be produced is not passed.
fn unproduced(files: &Files<'_>, results: &Kept, listed: &[String]) -> Result<(), Finding> {
    let produced = files.events.iter().any(|event| {
        matches!(&event.event, Event::Menu { ended: Some(ended), .. } if ended == UNPRODUCED)
    });
    let passed = results
        .items
        .iter()
        .find(|one| listed.contains(&one.item) && one.status == Status::Pass);
    match passed {
        Some(passed) if !produced => {
            bad(format!("{} passed without what it is about", passed.item))
        }
        _ => Ok(()),
    }
}

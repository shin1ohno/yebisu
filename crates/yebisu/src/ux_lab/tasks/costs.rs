//! What each answer of a run cost, and the part of a run in which there was
//! nothing to answer.
use super::{
    super::{
        fleet::{Happened, Phase, Question, Step},
        goal::Goal,
        world::{Entry, address},
    },
    Place, Setup,
    score::Facts,
};

/// What a question asks of the hand: to let an agent go on or stop it, to
/// choose between explained ways, or to write.
fn kind(question: &Question) -> &'static str {
    match question {
        question if question.options.is_empty() => "write",
        question if question.kind == "permission" => "allow",
        _ => "choose",
    }
}

/// One answer with the time and the touches since the one before.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct Cost {
    pub(crate) kind: &'static str,
    /// Without the time in which nobody waited.
    pub(crate) seconds: f64,
    /// Touches on the glass and keys.
    pub(crate) touches: usize,
}

/// The question that `place` asked as its step `step`.
fn question<'a>(setup: &'a Setup, place: &Place, step: usize) -> Option<&'a Question> {
    let host = setup.fleet.hosts.iter().find(|host| host.name == place.0)?;
    let agents = host.spaces.iter().flat_map(|s| &s.tabs).flatten();
    let mut named = agents.enumerate();
    let (_, agent) = named.find(|(at, _)| address(at + 1) == place.1)?;
    match agent.plan.get(step)? {
        Step::Ask(question) => Some(question),
        _ => None,
    }
}

/// The stretches before the last question in which nobody could be answered:
/// nobody asked, or the host was away. No design can shorten them.
fn idle_stretches(setup: &Setup, facts: &Facts) -> Vec<(f64, f64)> {
    if !matches!(setup.goal, Goal::Answer { .. } | Goal::Recover { .. }) {
        return Vec::new();
    }
    let mut open: Vec<(f64, f64)> = Vec::new();
    for (index, entry) in facts.log.iter().enumerate() {
        if !is_open(&entry.what) {
            continue;
        }
        let same = |later: &&Entry| {
            (&later.host, &later.agent) == (&entry.host, &entry.agent)
                && matches!(later.what, Happened::Answered { .. })
        };
        let answered = facts.log[index..].iter().find(same);
        let host = setup.fleet.hosts.iter().find(|h| h.name == entry.host);
        let down = host.into_iter().flat_map(|host| &host.down);
        let from = down
            .filter(|(from, until)| (*from..*until).contains(&entry.at))
            .fold(entry.at, |at, (_, until)| at.max(*until));
        open.push((from, answered.map_or(facts.end, |answer| answer.at)));
    }
    open.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut stretches = Vec::new();
    let mut until = facts.start;
    for (from, to) in open {
        let from = from.min(facts.end);
        if from > until {
            stretches.push((until, from));
        }
        until = until.max(to);
    }
    // Nobody has asked at all.
    if !facts.log.iter().any(|entry| is_open(&entry.what)) {
        stretches.push((facts.start, facts.end));
    }
    stretches
}

fn is_open(what: &Happened) -> bool {
    matches!(
        what,
        Happened::Phase {
            phase: Phase::Waiting
        }
    )
}

/// Seconds of the task in which there was nobody to answer.
pub(super) fn idle(setup: &Setup, facts: &Facts) -> f64 {
    let stretches = idle_stretches(setup, facts);
    let stretches = stretches.iter().map(|(from, to)| to - from);
    stretches.fold(0.0, |sum, seconds| sum + seconds)
}

/// Every answer to a question of the task in turn, right or wrong, with what
/// it cost; `touched` has the seconds of each touch since the start.
pub(super) fn costs(setup: &Setup, facts: &Facts, touched: &[f64]) -> Vec<Cost> {
    let stretches = idle_stretches(setup, facts);
    let mut before = facts.start;
    let mut costs = Vec::new();
    for entry in facts.log.iter().filter(|entry| entry.at >= facts.start) {
        let place = (entry.host.clone(), entry.agent.clone());
        let Happened::Answered { step, .. } = entry.what else {
            continue;
        };
        let Some(question) = question(setup, &place, step) else {
            continue;
        };
        let (from, to) = (before, entry.at);
        let idle = stretches.iter().map(|(a, b)| b.min(to) - a.max(from));
        let idle: f64 = idle.filter(|seconds| *seconds > 0.0).sum();
        let at = |seconds: &&f64| (from..to).contains(&(facts.start + **seconds));
        costs.push(Cost {
            kind: kind(question),
            seconds: super::score::round(to - from - idle),
            touches: touched.iter().filter(at).count(),
        });
        before = to;
    }
    costs
}

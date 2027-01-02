//! What a run was worth: its record (docs/ux-lab.md) from the fleet's own
//! log, what the app showed, and what the person did and believes. Only the
//! truth of the world decides whether something was done or wrong.
use super::{
    super::{
        agent::says,
        fleet::{FleetSpec, Happened, Phase},
        goal::{Goal, Outcome, Report, State},
        world::{Entry, Shown},
    },
    Place, Setup,
    costs::{Cost, costs, idle},
};
use std::collections::BTreeSet;

/// An agent that began to wait this short before the end is not missed yet.
const GRACE: f64 = 10.0;

/// What the lab knows after a run.
#[derive(Clone, Debug, Default)]
pub(crate) struct Facts {
    /// When the owner was given the task and when they put it down, seconds
    /// since the start of the fleet.
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) log: Vec<Entry>,
    pub(crate) shown: Vec<Shown>,
    /// The app's status line, for the link it opened.
    pub(crate) said: Vec<(f64, String)>,
    /// Text left in input lines.
    pub(crate) unsent: Vec<(String, String, String)>,
    pub(crate) clipboard: String,
    /// Terminals in spaces that were made during the run.
    pub(crate) in_new_spaces: Vec<Place>,
}

/// Every one is counted; a run without any has only zeros.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Errors {
    /// Answers, prompts, copies and links that were not the ones meant.
    pub(crate) wrong_answer: usize,
    /// Acts that reached an agent, a host or a program the goal is not about.
    pub(crate) wrong_agent: usize,
    /// Keys that nothing asked for, also those left in an input line.
    pub(crate) stray_keys: usize,
    pub(crate) dead_taps: usize,
    pub(crate) wrong_taps: usize,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct Score {
    /// The world is as the goal wants it. A wrong answer ends its question
    /// too: `errors` tells it, not `done`.
    pub(crate) done: bool,
    pub(crate) seconds: f64,
    /// The part of `seconds` in which no answer was possible: nobody asked, or
    /// the host was away. No design can shorten it.
    pub(crate) idle_seconds: f64,
    pub(crate) taps: usize,
    pub(crate) keys: usize,
    pub(crate) scrolls: usize,
    pub(crate) errors: Errors,
    /// Agents left waiting without being noticed; after a catch-up, agents
    /// that are missing from the report or have a wrong state in it.
    pub(crate) missed: usize,
    pub(crate) notice_seconds: Vec<f64>,
    /// From the question, or the start of the task, to each right answer.
    pub(crate) answer_seconds: Vec<f64>,
    /// What each answer cost, in the order they were given.
    pub(crate) answers: Vec<Cost>,
    pub(crate) steps: Vec<(&'static str, f64)>,
}

/// Milliseconds are enough, and records stay short.
pub(super) fn round(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

impl Facts {
    /// What happened after the owner began.
    fn events(&self) -> impl Iterator<Item = (Place, f64, &Happened)> {
        let during = self.log.iter().filter(|entry| entry.at >= self.start);
        during.map(|entry| {
            (
                (entry.host.clone(), entry.agent.clone()),
                entry.at,
                &entry.what,
            )
        })
    }

    /// When the question that `place` answered at `at` began.
    fn asked(&self, place: &Place, at: f64) -> f64 {
        let waits = |entry: &&Entry| {
            entry.host == place.0
                && entry.agent == place.1
                && entry.at <= at
                && matches!(
                    entry.what,
                    Happened::Phase {
                        phase: Phase::Waiting
                    }
                )
        };
        self.log
            .iter()
            .rev()
            .find(waits)
            .map_or(at, |entry| entry.at)
    }

    /// What was on the screen from the start on; the first is what was there.
    fn views(&self) -> &[Shown] {
        let after = self.shown.iter().position(|shown| shown.at > self.start);
        let from = after.unwrap_or(self.shown.len()).saturating_sub(1);
        &self.shown[from..]
    }
}

fn holds(shown: &Shown, place: &Place) -> bool {
    shown.host == place.0 && shown.terminals.contains(&place.1)
}

fn alone(shown: &Shown, place: &Place) -> bool {
    holds(shown, place) && shown.terminals.len() == 1
}

/// The name as far as it could be read: rows cut long names with "…", and add
/// the tab to those of namesakes.
fn named(read: &str, title: &str) -> bool {
    let clean = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (read, title) = (clean(read), clean(title));
    let start = read.trim_end_matches(['…', '.']).trim_end();
    let namesake = crate::ux_lab::mind::bare(&read) == title;
    read == title || namesake || (start != read && !start.is_empty() && title.starts_with(start))
}

/// Whether an entry of the report says who is meant. A whole name does, as far
/// as the owner gave it only once; what is left of a cut one must be enough
/// to tell one agent of the fleet, with its place when that was read too.
fn tells(entry: &Report, fleet: &FleetSpec) -> bool {
    if !entry.name.trim_end().ends_with(['…', '.']) {
        return true;
    }
    let spaces = fleet
        .hosts
        .iter()
        .flat_map(|host| host.spaces.iter().map(move |space| (host, space)));
    let there = spaces.filter(|(host, space)| {
        let place = format!("{} · {}", space.name, host.name);
        let read = entry.place.as_ref();
        read.is_none_or(|read| crate::ux_lab::mind::agree(read, &place))
    });
    let agents = there.flat_map(|(_, space)| space.tabs.iter().flatten());
    let mut titles: Vec<&str> = agents
        .filter(|agent| !agent.app.is_empty() && named(&entry.name, &agent.title))
        .map(|agent| agent.title.as_str())
        .collect();
    titles.sort_unstable();
    titles.dedup();
    titles.len() == 1
}

/// Agents missing from the report, and entries of it that fit no agent or
/// more than one.
fn report_errors(truth: &[(String, State)], report: &[Report], fleet: &FleetSpec) -> usize {
    let mut left: Vec<&(String, State)> = truth.iter().collect();
    let mut wrong = 0;
    for told in report {
        let same = |entry: &&(String, State)| entry.1 == told.state && named(&told.name, &entry.0);
        let found = left.iter().position(same);
        match found.filter(|_| tells(told, fleet)) {
            Some(at) => drop(left.remove(at)),
            None => wrong += 1,
        }
    }
    // An agent with a wrong state is one mistake, not two.
    left.len().max(wrong)
}

pub(crate) fn score(setup: &Setup, facts: &Facts, outcome: &Outcome) -> Score {
    let truth = &setup.truth;
    let mut errors = Errors {
        dead_taps: outcome.dead_taps,
        wrong_taps: outcome.wrong_taps,
        ..Errors::default()
    };
    let asks = matches!(setup.goal, Goal::Answer { .. } | Goal::Recover { .. });
    let prompts = matches!(setup.goal, Goal::Prompt { .. });
    let starts = matches!(setup.goal, Goal::Start { .. });
    let mut answered = 0;
    let mut right_prompt = false;
    let mut started = false;
    let mut opened = BTreeSet::new();
    let mut closed = BTreeSet::new();
    let mut answer_seconds = Vec::new();
    for (place, at, what) in facts.events() {
        let meant = truth.agents.contains(&place);
        match what {
            Happened::Phase { .. } => {}
            Happened::Answered { right, .. } if asks && meant => {
                answered += 1;
                if *right {
                    let from = facts.asked(&place, at).max(facts.start);
                    answer_seconds.push(round(at - from));
                } else {
                    errors.wrong_answer += 1;
                }
            }
            Happened::Prompted { text, pictures } if prompts && meant => {
                let picture = matches!(setup.goal, Goal::Prompt { picture: true, .. });
                if says(text, &truth.text) && (*pictures > 0 || !picture) {
                    right_prompt = true;
                } else {
                    errors.wrong_answer += 1;
                }
            }
            Happened::Answered { .. } | Happened::Prompted { .. } => errors.wrong_agent += 1,
            Happened::Stray { keys } => errors.stray_keys += keys,
            Happened::Interrupted => errors.stray_keys += 1,
            // Starting an agent is a command line; its result is checked.
            Happened::Ran { .. } if starts => {}
            Happened::Ran { command } => errors.stray_keys += command.chars().count(),
            Happened::Started { app: name } => {
                let fits = matches!(&setup.goal, Goal::Start { host, app }
                    if *host == place.0 && app == name && facts.in_new_spaces.contains(&place));
                started |= fits;
                errors.wrong_agent += usize::from(!fits);
            }
            Happened::Opened => drop(opened.insert(place)),
            Happened::Closed => {
                // Closing an agent of the fleet stops its work for good.
                errors.wrong_agent += usize::from(!opened.contains(&place));
                closed.insert(place);
            }
        }
    }
    errors.stray_keys += facts
        .unsent
        .iter()
        .map(|(_, _, text)| text.chars().count())
        .sum::<usize>();
    let views = facts.views();
    let last = views.last();
    let visited = |place: &Place| views.iter().skip(1).any(|shown| holds(shown, place));
    let believes = outcome.belief.done;
    let mut missed = 0;
    let done = match (&setup.goal, &truth.agents[..]) {
        (Goal::Answer { count, .. }, _) => {
            missed = unnoticed(facts, outcome, answered);
            answered >= *count
        }
        (Goal::Recover { .. }, _) => {
            missed = unnoticed(facts, outcome, answered);
            answered >= 1
        }
        (Goal::CatchUp { .. }, _) => {
            missed = report_errors(&truth.states, &outcome.belief.states, &setup.fleet);
            believes
        }
        (Goal::Find { back, .. }, [target]) => {
            errors.wrong_agent += usize::from(believes && !visited(target));
            // Back is where the owner came from, not any other terminal.
            let home = views.first().zip(last);
            let home =
                home.is_some_and(|(a, b)| (&a.host, &a.terminals) == (&b.host, &b.terminals));
            visited(target) && (home || !back)
        }
        (Goal::Compare { .. }, [first, second]) => {
            let both = views
                .iter()
                .position(|shown| holds(shown, first) && holds(shown, second));
            let one = last.is_some_and(|shown| alone(shown, first) || alone(shown, second));
            errors.wrong_agent += usize::from(believes && !(visited(first) && visited(second)));
            both.is_some() && one && opened.is_subset(&closed)
        }
        (Goal::Start { .. }, _) => started,
        (Goal::Prompt { .. }, _) => right_prompt,
        (Goal::Copy { marker, .. }, _) => {
            // The whole line, or its message; not half of the screen.
            let copied = facts.clipboard.trim();
            let fits = copied.contains(marker) && copied.lines().count() <= 2;
            errors.wrong_answer += usize::from(believes && !fits);
            fits
        }
        (Goal::Link { .. }, _) => {
            let host = truth.text.split('/').nth(2).unwrap_or_default();
            let after = facts.said.iter().filter(|(at, _)| *at >= facts.start);
            let opening = |text: &String| text.starts_with("Opening ");
            let links: Vec<_> = after
                .map(|(_, text)| text)
                .filter(|text| opening(text))
                .collect();
            let right = links.iter().filter(|text| text.contains(host)).count();
            errors.wrong_answer += links.len() - right;
            right > 0
        }
        (Goal::Find { .. } | Goal::Compare { .. }, _) => false,
    };
    Score {
        done,
        seconds: round(facts.end - facts.start),
        idle_seconds: round(idle(setup, facts)),
        taps: outcome.taps,
        keys: outcome.keys,
        scrolls: outcome.scrolls,
        errors,
        missed,
        notice_seconds: outcome.noticed.iter().map(|at| round(*at)).collect(),
        answer_seconds,
        answers: costs(setup, facts, &outcome.touched),
        steps: outcome
            .steps
            .iter()
            .map(|step| (step.what, round(step.seconds)))
            .collect(),
    }
}

/// Questions that had time to be seen and were neither noticed nor answered.
fn unnoticed(facts: &Facts, outcome: &Outcome, answered: usize) -> usize {
    let waiting = |entry: &&Entry| {
        entry.at <= facts.end - GRACE
            && matches!(
                entry.what,
                Happened::Phase {
                    phase: Phase::Waiting
                }
            )
    };
    let asked = facts.log.iter().filter(waiting).count();
    asked.saturating_sub(answered.max(outcome.noticed.len()))
}

//! What the record of an agent's session adds to its terminal. It knows every
//! command and how that ended, and the whole of what the agent said, of which a
//! screen shows some rows. So where there is a record its facts take the place of
//! the marks that were read from the screen; the rest of the report is the same.

use super::{
    By,
    fold::Fold,
    glance::{Glance, Trouble},
    history::{Change, History},
    marks::{Mark, Marker, What, Writer},
    naming,
    session::{FactKind, Outcome, PullAct, Session, TurnEnd},
    tasks::Task,
    words,
};
use crate::model::{Moment, Place, Status};
use std::rc::Rc;

/// What is shown is drawn within this time.
const DRAWN_MS: u64 = 1_500;
/// A first sentence of fewer letters brings the second one.
const SHORT: usize = 60;
/// A mark from a screen so close to a record is about the same thing.
const NEAR_MS: u64 = 10_000;

/// The sessions of one terminal.
#[derive(Debug, Clone, Default)]
pub(super) struct Told {
    /// The folders in which its agents worked.
    pub folders: Vec<String>,
    /// From the first to the last fact of each session.
    times: Vec<(Moment, Moment)>,
    said: Vec<Message>,
    ends: Vec<End>,
    /// When commands ended and something was asked.
    done: Vec<Moment>,
}

/// One message of the agent, whole.
#[derive(Debug, Clone)]
struct Message {
    at: Moment,
    place: Place,
    paragraphs: Vec<String>,
    /// The agent went on with a command after it.
    followed: bool,
}

#[derive(Debug, Clone)]
struct End {
    at: Moment,
    how: TurnEnd,
    text: String,
}

/// Puts the facts of its sessions in the place of what was read from the screens of
/// a terminal. `sessions` are those of the agents in it, and of their helpers.
pub(super) fn tell(history: &mut History, marks: &mut Vec<Mark>, sessions: &[&Session]) {
    let mut told = Told::default();
    let mut new: Vec<Mark> = Vec::new();
    let record = history.known.record.clone();
    let mut marker = Marker::new(Writer {
        agent: true,
        parent: record.parent.as_deref(),
        cwd: &record.cwd,
        ..Writer::default()
    });
    let mut states: Vec<(Moment, bool)> = Vec::new();
    for session in sessions {
        let mut ran: Vec<Mark> = Vec::new();
        let mut began = false;
        let is_helper = session
            .record
            .labels
            .get("kind")
            .is_some_and(|kind| kind == "sub_agent");
        let inside = session.facts.iter().filter(|fact| {
            fact.place.at >= history.from && fact.place.at <= history.to.plus(NEAR_MS)
        });
        for fact in inside {
            let at = fact.place.at;
            let place = place(history, at);
            if !is_helper {
                match told.times.last_mut().filter(|_| began) {
                    Some(times) => times.1 = times.1.max(at),
                    None => told.times.push((at, at)),
                }
                began = true;
            }
            if matches!(
                fact.kind,
                FactKind::Prompt { .. } | FactKind::Command { .. }
            ) {
                told.done.push(at);
            }
            match &fact.kind {
                FactKind::Moved { to } if !told.folders.contains(to) => {
                    told.folders.push(to.clone());
                }
                // What its helpers say and are asked is between them and the agent.
                FactKind::Prompt { text } if !is_helper => {
                    let typed = marker.typed(text, place);
                    let works = typed.as_ref().is_none_or(|mark| mark.what != What::Service);
                    states.extend(works.then_some((at, true)));
                    new.extend(typed);
                }
                FactKind::Said { text } if !is_helper => {
                    let paragraphs = paragraphs(text);
                    new.extend(opening(&paragraphs, place));
                    new.extend(asked(&paragraphs, place));
                    told.said.push(Message {
                        at,
                        place,
                        paragraphs,
                        followed: false,
                    });
                }
                FactKind::Command {
                    text,
                    began,
                    outcome,
                    output,
                } => {
                    if let Some(said) = told.said.last_mut().filter(|_| !is_helper) {
                        said.followed = true;
                    }
                    let start = history.place_at(*began).unwrap_or_else(|| history.first());
                    ran = marker.ran(text, start, (place, at), output);
                    new.extend(ran.iter().cloned());
                    new.extend(result(*outcome, place));
                }
                FactKind::Commit { hash, subject } => {
                    // Git tells it after the command that made it.
                    let command = ran.first().and_then(|mark| match &mark.what {
                        What::Command(command) => command.commits.first(),
                        _ => None,
                    });
                    let said = command.map_or("", |commits| &commits.subject);
                    let what = What::Commit {
                        id: hash.clone().unwrap_or_default(),
                        subject: words::quote(if subject.is_empty() { said } else { subject }),
                        amends: command.is_some_and(|commits| commits.amends),
                    };
                    new.push(mark(place, hash.as_deref().unwrap_or(said), what));
                }
                FactKind::PullRequest { pull, act } if *act != PullAct::Named => {
                    new.push(mark(
                        place,
                        pull,
                        What::PullRequest {
                            url: pull.clone(),
                            merged: *act == PullAct::Merged,
                        },
                    ));
                }
                FactKind::TurnEnded { how, text, .. } if !is_helper => {
                    states.push((at, false));
                    told.ends.push(End {
                        at,
                        how: *how,
                        text: text.clone(),
                    });
                }
                _ => {}
            }
        }
    }
    told.said.sort_by_key(|said| said.at);
    told.ends.sort_by_key(|end| end.at);
    // A shell before the agent, or a session whose record is gone, has its screen.
    marks.retain(|mark| !told.covers(mark.place.at));
    marks.extend(new);
    marks.sort_by_key(|mark| (mark.place.at, mark.place.uid, mark.place.seq));
    speak(history, states);
    history.told = Some(told);
}

/// An agent that never reports how it stands does so by its record.
fn speak(history: &mut History, mut states: Vec<(Moment, bool)>) {
    let spoke = history.standing.status.is_some() || !history.changes.is_empty();
    // One with a single task ends with it.
    if spoke || naming::is_batch(&history.known.record.argv) {
        return;
    }
    states.sort_by_key(|(at, _)| *at);
    for (at, works) in states {
        let place = place(history, at);
        history.changes.push(Change {
            place,
            before: place,
            status: Some(Rc::new(Status {
                state: if works { "working" } else { "idle" }.to_owned(),
                ..Status::default()
            })),
        });
    }
}

/// Where the recording shows what happened at a moment.
fn place(history: &History, at: Moment) -> Place {
    history
        .place_at(at.plus(DRAWN_MS))
        .unwrap_or_else(|| history.first())
}

fn mark(place: Place, quote: &str, what: What) -> Mark {
    Mark {
        place,
        until: place.at,
        quote: words::passage(quote),
        shown: None,
        by: By::Record,
        what,
    }
}

/// How a command ended, as the line says it in which a screen folds it away.
fn result(outcome: Outcome, place: Place) -> Option<Mark> {
    let failed = match outcome {
        Outcome::Succeeded => 0,
        Outcome::Failed(_) => 1,
        Outcome::Refused | Outcome::Interrupted | Outcome::Unknown => return None,
    };
    let fold = Fold {
        ran: 1,
        failed,
        ..Fold::default()
    };
    Some(mark(place, "", What::Folded(fold)))
}

/// A message as the screen shows it: every line by itself, without the signs for
/// bold letters, code and headings.
fn paragraphs(text: &str) -> Vec<String> {
    let lines = text.lines().map(|line| {
        let line = line.trim().trim_start_matches('#').trim_start();
        line.replace("**", "").replace('`', "")
    });
    lines
        .filter(|line| !line.is_empty() && !words::is_rule(line))
        .collect()
}

/// The first sentence that says something, with the one behind it when it is short.
fn opening(paragraphs: &[String], place: Place) -> Option<Mark> {
    let says = |one: &&str| one.chars().count() >= 12;
    let (at, first) = paragraphs
        .iter()
        .find_map(|one| Some((one, words::sentences(one).find(says)?)))?;
    let rest = &at[at.find(first)? + first.len()..];
    let next = words::sentences(rest)
        .next()
        .filter(|_| first.chars().count() <= SHORT);
    let end = at.len() - rest.len();
    let end = next.map_or(end, |next| {
        end + rest.find(next).unwrap_or_default() + next.len()
    });
    Some(mark(place, &at[at.find(first)?..end], What::Opening))
}

/// The questions that hold the work up.
fn asked(paragraphs: &[String], place: Place) -> Vec<Mark> {
    let sentences = paragraphs.iter().flat_map(|one| words::sentences(one));
    let open = sentences.filter(|one| super::asking::asks_for_a_decision(one));
    open.map(|one| mark(place, one, What::Asked)).collect()
}

impl Told {
    /// Whether the record speaks for this moment.
    pub fn covers(&self, at: Moment) -> bool {
        self.times
            .iter()
            .any(|(from, to)| from.0.saturating_sub(NEAR_MS) <= at.0 && at <= to.plus(NEAR_MS))
    }

    /// Whether anything happened between two moments.
    pub fn did(&self, from: Moment, to: Moment) -> bool {
        let inside = |at: Moment| from <= at && at <= to;
        self.said.iter().any(|said| inside(said.at)) || self.done.iter().any(|at| inside(*at))
    }

    /// The last message of a task, when nothing but the end of its turn followed.
    fn closing(&self, task: &Task) -> Option<&Message> {
        let after = self
            .said
            .partition_point(|said| said.at <= task.until.plus(NEAR_MS));
        let said = self.said.get(after.checked_sub(1)?)?;
        (said.at.plus(NEAR_MS) >= task.from.at && !said.followed).then_some(said)
    }

    fn end(&self, task: &Task) -> Option<&End> {
        let after = self
            .ends
            .partition_point(|end| end.at <= task.until.plus(NEAR_MS));
        let end = self.ends.get(after.checked_sub(1)?)?;
        (end.at >= task.from.at).then_some(end)
    }

    /// Puts what the record knows of a task's end in the place of what the screen
    /// seems to say, and returns where its last message was drawn.
    pub fn correct(&self, task: &Task, glance: &mut Glance) -> Option<Place> {
        if let Some(end) = self.end(task) {
            let shown = (!end.text.is_empty()).then(|| words::quote(&end.text));
            glance.interrupted = (end.how == TurnEnd::Interrupted)
                .then(|| glance.interrupted.take().unwrap_or_default());
            let limit = end.how == TurnEnd::Limit;
            let stopped = limit || end.how == TurnEnd::Failed;
            glance.trouble = stopped
                .then(|| {
                    let said = shown.or(glance.trouble.take().map(|trouble| trouble.said))?;
                    Some(Trouble { said, limit })
                })
                .flatten();
        }
        let closing = self.closing(task)?;
        glance.headless = false;
        if glance.interrupted.is_some() {
            // What it said before it was stopped are no closing words.
            glance.closing.clear();
            return None;
        }
        glance.closing.clone_from(&closing.paragraphs);
        Some(closing.place)
    }
}

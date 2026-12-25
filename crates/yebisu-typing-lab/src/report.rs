//! Scores added up, for a person and for a program.

use crate::{
    Result,
    net::{App, Profile},
    predictor::Kind,
    recording::{Header, Recording},
    replay::{self, Faults, ORIGIN, Schedule},
    score::{KeyScore, Reason, Scorer},
    session::{Session, Typed},
    truth::{Truth, Truths},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use yebisu_predict::Key;

/// With this many typed characters, a session must have input keys.
const ENOUGH: usize = 20;

/// A recording, ready to be replayed any number of times.
#[derive(Debug)]
pub struct Loaded {
    pub path: PathBuf,
    pub session: Session,
    pub truths: Truths,
    /// Steps marked secret that the server showed: the script is wrong there.
    pub shown_secrets: Vec<u32>,
}

impl Loaded {
    pub fn read(path: &Path) -> Result<Self> {
        Ok(Self::new(
            path.to_owned(),
            Session::new(&Recording::read(path)?)?,
        ))
    }

    /// Finds the truths. Where the server showed what a step marked secret
    /// typed, the mark is wrong: that step is not scored, and only the
    /// terminal's own flags say which of its keys are secret.
    pub fn new(path: PathBuf, mut session: Session) -> Self {
        let mut truths = Truths::new(&session);
        let shown = shown_secrets(&session, &truths);
        if !shown.is_empty() {
            for key in &mut session.keys {
                if shown.contains(&key.note.step) {
                    key.note.secret = false;
                    key.note.input = false;
                }
            }
            truths = Truths::new(&session);
        }
        Self {
            path,
            session,
            truths,
            shown_secrets: shown,
        }
    }

    /// Text keys that a script types into an input line, and how many of them
    /// are input keys, when that is fewer than half: most likely no caret was
    /// found, and the session's score says little.
    pub fn mostly_unscored(&self) -> Option<(usize, usize)> {
        let typed = |key: &&(&Typed, &Truth)| {
            matches!(key.0.key, Some(Key::Text(_))) && key.0.note.input && !key.0.is_secret()
        };
        let keys: Vec<_> = self.session.keys.iter().zip(&self.truths.keys).collect();
        let keys: Vec<_> = keys.iter().filter(typed).collect();
        let input = keys.iter().filter(|(key, truth)| truth.is_input(key));
        let (typed, input) = (keys.len(), input.count());
        (typed >= ENOUGH && 2 * input < typed).then_some((typed, input))
    }
}

fn shown_secrets(session: &Session, truths: &Truths) -> Vec<u32> {
    let timeline = &session.timeline;
    let mut steps = Vec::new();
    for (last, run) in session.secrets() {
        let truth = truths.keys[last];
        let (before, after) = (timeline.state(truth.before), timeline.state(truth.state));
        let Some((row, _)) = after.line() else {
            continue;
        };
        let line = crate::shown::line_text(timeline, &row.cells);
        if after.caret != before.caret && line.contains(run.trim()) {
            steps.push(session.keys[last].note.step);
        }
    }
    steps
}

/// How to replay.
#[derive(Clone, Debug)]
pub struct Setup {
    pub app: App,
    pub engine: Kind,
    pub receipts: bool,
    /// What only Herdr 2 tells about the program.
    pub hints: bool,
}

/// Sums over keys; every field can be added.
#[derive(Clone, Debug, Default)]
pub struct Totals {
    pub sessions: usize,
    pub keys: usize,
    pub input: usize,
    /// Input keys judged with a later key, not on their own.
    pub grouped: usize,
    pub judged: usize,
    pub visible: usize,
    pub stale_suggestions: usize,
    pub wrong: usize,
    pub wrong_cells: usize,
    pub wrong_caret: usize,
    /// Keys inside a group for which nothing says what the screen was.
    pub unjudged: usize,
    /// Wrong letters drawn on purpose, those found, and those not found
    /// because their key is unjudged.
    pub lies_told: usize,
    pub lies_found: usize,
    pub lies_unjudged: usize,
    pub secret: usize,
    pub leaked: usize,
    pub stray: usize,
    pub repaired: usize,
    pub repair_frames: u32,
    pub repair_longest: u64,
    pub drawn: usize,
    pub silent: usize,
    pub withheld: usize,
    /// Press to first correct pixel for every judged key, in us.
    pub first: Vec<u64>,
    /// Judged keys whose result never stood on the screen.
    pub never: usize,
    /// Cells of the last screen that differ from the same without a guess.
    pub final_guessed: usize,
    /// Cells of the emulator's last screen that differ from the server's own.
    pub final_server: usize,
    /// Sessions whose typed text mostly did not become input keys.
    pub mostly_unscored: usize,
    /// Sessions without the server's own final screen.
    pub final_unknown: usize,
    pub faults: Faults,
}

impl Totals {
    fn key(&mut self, score: &KeyScore, secret: bool) {
        self.keys += 1;
        self.secret += usize::from(secret);
        self.input += usize::from(score.input);
        self.grouped += usize::from(score.input && !score.judged);
        self.wrong += usize::from(score.wrong > 0);
        self.wrong_cells += score.wrong;
        self.wrong_caret += usize::from(score.wrong_caret && score.wrong == 0);
        self.unjudged += usize::from(score.unjudged);
        self.leaked += usize::from(score.leaked);
        self.repaired += usize::from(score.repair_frames > 0);
        self.repair_frames = self.repair_frames.max(score.repair_frames);
        self.repair_longest = self.repair_longest.max(score.repair);
        if score.input {
            match score.reason {
                Reason::Drawn => self.drawn += 1,
                Reason::Silent => self.silent += 1,
                Reason::Withheld => self.withheld += 1,
                Reason::Unknown => {}
            }
        }
        if score.judged {
            self.judged += 1;
            self.visible += usize::from(score.visible);
            self.stale_suggestions += usize::from(score.stale_suggestion);
            match score.first {
                Some(first) => self.first.push(first),
                None => self.never += 1,
            }
        }
    }

    pub fn add(&mut self, other: &Self) {
        self.sessions += other.sessions;
        self.keys += other.keys;
        self.input += other.input;
        self.grouped += other.grouped;
        self.judged += other.judged;
        self.visible += other.visible;
        self.stale_suggestions += other.stale_suggestions;
        self.wrong += other.wrong;
        self.wrong_cells += other.wrong_cells;
        self.wrong_caret += other.wrong_caret;
        self.unjudged += other.unjudged;
        self.lies_told += other.lies_told;
        self.lies_found += other.lies_found;
        self.lies_unjudged += other.lies_unjudged;
        self.secret += other.secret;
        self.leaked += other.leaked;
        self.stray += other.stray;
        self.repaired += other.repaired;
        self.repair_frames = self.repair_frames.max(other.repair_frames);
        self.repair_longest = self.repair_longest.max(other.repair_longest);
        self.drawn += other.drawn;
        self.silent += other.silent;
        self.withheld += other.withheld;
        self.first.extend(&other.first);
        self.never += other.never;
        self.final_guessed += other.final_guessed;
        self.final_server += other.final_server;
        self.mostly_unscored += other.mostly_unscored;
        self.final_unknown += other.final_unknown;
        self.faults.stuck += other.faults.stuck;
        self.faults.refused += other.faults.refused;
    }

    pub fn visible_share(&self) -> f64 {
        share(self.visible, self.judged)
    }

    /// In milliseconds.
    pub fn first_at(&self, share: f64) -> f64 {
        let mut sorted = self.first.clone();
        sorted.sort_unstable();
        let last = sorted.len().saturating_sub(1);
        let index = ((sorted.len() as f64 * share).ceil() as usize).saturating_sub(1);
        sorted
            .get(index.min(last))
            .map_or(0.0, |&us| us as f64 / 1000.0)
    }

    pub fn per_thousand(&self, count: usize) -> f64 {
        10.0 * share(count, self.input)
    }

    pub fn json(&self) -> Value {
        json!({
            // keep-sorted start
            "drawn": self.drawn,
            "engine_refused": self.faults.refused,
            "engine_stuck": self.faults.stuck,
            "final_cells_guessed": self.final_guessed,
            "final_cells_server": self.final_server,
            "final_unknown": self.final_unknown,
            "first_ms_p50": self.first_at(0.50),
            "first_ms_p95": self.first_at(0.95),
            "grouped": self.grouped,
            "input_keys": self.input,
            "judged": self.judged,
            "keys": self.keys,
            "leaked": self.leaked,
            "lies_found": self.lies_found,
            "lies_told": self.lies_told,
            "lies_unjudged": self.lies_unjudged,
            "mostly_unscored": self.mostly_unscored,
            "never": self.never,
            "repair_frames_max": self.repair_frames,
            "repair_ms_max": self.repair_longest as f64 / 1000.0,
            "repaired_late": self.repaired,
            "secret_keys": self.secret,
            "sessions": self.sessions,
            "silent": self.silent,
            "stale_suggestions": self.stale_suggestions,
            "stray": self.stray,
            "unjudged": self.unjudged,
            "unjudged_percent": share(self.unjudged, self.keys),
            "visible": self.visible,
            "visible_percent": self.visible_share(),
            "withheld": self.withheld,
            "wrong": self.wrong,
            "wrong_caret": self.wrong_caret,
            "wrong_caret_per_1000": self.per_thousand(self.wrong_caret),
            "wrong_cells": self.wrong_cells,
            "wrong_per_1000": self.per_thousand(self.wrong),
            // keep-sorted end
        })
    }
}

/// In percent; 0 when there is nothing to judge.
pub fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    100.0 * part as f64 / whole as f64
}

/// Replays one session and scores it.
pub fn score(loaded: &Loaded, profile: &Profile, setup: &Setup) -> Totals {
    let session = &loaded.session;
    let mut schedule = Schedule::new(session, profile, &setup.app, setup.receipts);
    schedule.hints = setup.hints;
    let mut scorer = Scorer::new(session, &loaded.truths, &schedule, setup.app.draw, false);
    let mut engine = setup
        .engine
        .start(&session.timeline, &loaded.truths, &session.header.name);
    let faults = replay::run(session, &schedule, &mut *engine, &mut scorer);
    let end = schedule.steps.last().map_or(ORIGIN, |(time, _)| *time);
    let ending = scorer.finish(end);
    let mut totals = Totals {
        sessions: 1,
        stray: usize::try_from(scorer.stray).unwrap_or(usize::MAX),
        final_guessed: ending.guessed,
        final_server: ending.server.unwrap_or(0),
        mostly_unscored: usize::from(loaded.mostly_unscored().is_some()),
        final_unknown: usize::from(ending.server.is_none()),
        faults,
        ..Totals::default()
    };
    for (score, key) in scorer.keys.iter().zip(&session.keys) {
        totals.key(score, key.is_secret());
    }
    for lie in engine.lies() {
        let score = &scorer.keys[lie.key];
        totals.lies_told += 1;
        if score.wrong > 0 {
            totals.lies_found += 1;
        } else if score.unjudged {
            totals.lies_unjudged += 1;
        }
    }
    totals
}

pub fn title(header: &Header) -> String {
    [&header.program, &header.version, &header.variant]
        .into_iter()
        .filter(|part| !part.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn headings() -> String {
    format!(
        "{:<30} {:>5} {:>6} {:>8} {:>8} {:>13} {:>7} {:>5} {:>17} {:>9} {:>6} {:>6} {:>8} {:>5}",
        "",
        "keys",
        "input",
        "vis<10ms",
        "wrong/k",
        "unjudged",
        "caret/k",
        "leak",
        "first p50/p95 ms",
        "repair",
        "group",
        "silent",
        "withheld",
        "final",
    )
}

/// One line of the table under `headings`.
pub fn line(name: &str, totals: &Totals) -> String {
    let name: String = name.chars().take(30).collect();
    let mut line = format!(
        "{name:<30} {:>5} {:>6} {:>7.2}% {:>8.2} {:>5} {:>6.2}% {:>7.2} {:>5} {:>8.1}/{:<8.1} {:>2}f{:>4}ms {:>5.1}% {:>6} {:>8} {:>5}",
        totals.keys,
        totals.input,
        totals.visible_share(),
        totals.per_thousand(totals.wrong),
        totals.unjudged,
        share(totals.unjudged, totals.keys),
        totals.per_thousand(totals.wrong_caret),
        totals.leaked,
        totals.first_at(0.50),
        totals.first_at(0.95),
        totals.repair_frames,
        totals.repair_longest / 1000,
        share(totals.grouped, totals.input),
        totals.silent,
        totals.withheld,
        totals.final_guessed,
    );
    let count = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
    let notes = [
        ("stale-suggestion", totals.stale_suggestions),
        ("stray", totals.stray),
        ("never", totals.never),
        ("MOSTLY-UNSCORED-SESSIONS", totals.mostly_unscored),
        ("emulator-not-server", totals.final_server),
        ("no-server-screen", totals.final_unknown),
        ("ENGINE-STUCK", count(totals.faults.stuck)),
        ("ENGINE-REFUSED", count(totals.faults.refused)),
    ];
    for (name, count) in notes {
        if count > 0 {
            line.push_str(&format!(" {name}={count}"));
        }
    }
    if totals.lies_told > 0 {
        line.push_str(&format!(
            " LIES found {} of {} told, {} more in unjudged keys",
            totals.lies_found, totals.lies_told, totals.lies_unjudged
        ));
    }
    line
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;

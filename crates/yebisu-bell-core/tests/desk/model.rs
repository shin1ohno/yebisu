//! A second, slower and simpler description of the desk, and a random walk that
//! compares both after every step.
//!
//! The model never looks into a card or an answer. Every made-up answer carries
//! the verdict it was built to deserve ([`Merit`]), so the desk's reading of
//! cards is checked too.

use crate::{
    shapes::{Shape, shapes},
    support::{Device, Random, answer},
};
use std::collections::HashMap;
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    desk::{Closed, Decision, Desk, HandOver, MAX_CLOSED, MAX_DECIDED, MAX_OPEN, Outcome},
    framed,
    id::{DeviceId, Digest, HostId, QuestionId, RequestId},
    trust::Level::{Locked, Presence, Unlocked},
};

/// What an answer deserves while its question is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Merit {
    Good,
    Refused(Outcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Truth {
    Open,
    /// The index of the press in `presses`.
    HandedOver(usize),
    Ended(Closed),
}

struct Asked {
    card: Card,
    shape: usize,
    expires_at: u64,
    truth: Truth,
    /// How many questions had ended when this one did.
    ended: Option<usize>,
    /// Of an earlier run of the origin.
    old_run: bool,
    reported: bool,
}

struct Pressed {
    key: (DeviceId, RequestId),
    content: [u8; 32],
    /// `None` while it is handed over.
    result: Option<Outcome>,
    /// How many presses had been remembered when this one was.
    at: usize,
}

/// An answer on its way, or one that was delivered and may come again.
#[derive(Clone)]
struct Letter {
    answer: Answer,
    /// An index into `devices`.
    from: usize,
    merit: Merit,
}

#[derive(Default)]
pub struct Tally {
    pub decisions: HashMap<String, usize>,
    pub most_waiting: usize,
}

pub struct Walk {
    random: Random,
    steps: usize,
    now: u64,
    desk: Desk,
    devices: Vec<Device>,
    paired: Vec<bool>,
    shapes: Vec<Shape>,
    asked: Vec<Asked>,
    ended: usize,
    presses: Vec<Pressed>,
    remembered: usize,
    letters: Vec<Letter>,
    commits: HashMap<QuestionId, usize>,
    pub tally: Tally,
}

impl Walk {
    pub fn new(seed: u64) -> Self {
        Self {
            random: Random::new(seed),
            steps: 0,
            now: 1,
            desk: Desk::new(),
            devices: vec![
                Device::new("phone", true),
                Device::new("tablet", true),
                Device::new("watch", false),
                Device::new("stranger", true),
            ],
            paired: vec![true, true, true, false],
            shapes: shapes(),
            asked: Vec::new(),
            ended: 0,
            presses: Vec::new(),
            remembered: 0,
            letters: Vec::new(),
            commits: HashMap::new(),
            tally: Tally::default(),
        }
    }

    pub fn step(&mut self) {
        self.steps += 1;
        self.now += self.random.below(40) as u64;
        if self.steps.is_multiple_of(2_900) {
            self.restart();
        }
        match self.random.below(1_000) {
            0..220 => self.open(),
            220..224 => (0..80).for_each(|_| self.open()),
            224..500 => self.write(),
            500..790 => self.deliver(),
            790..880 => self.settle(),
            880..930 => self.close(),
            930..980 => self.expire(),
            980..990 => self.revoke_or_pair(),
            990..995 => self.crowd(),
            995 => self.withdraw_all(),
            _ => self.now += 3_000,
        }
        self.compare();
    }

    fn open(&mut self) {
        let shape = self.random.below(self.shapes.len());
        let mut draft = self.shapes[shape].draft.clone();
        draft.question = QuestionId::from_bytes(self.random.bytes());
        draft.asked_ms += self.random.below(1_000) as u64;
        let card = draft.finish().unwrap();
        let expires_at = self.now + 200 + self.random.below(12_000) as u64;
        let waiting = self.waiting().count();
        let opened = self.desk.open(card.clone(), expires_at);
        assert_eq!(opened.is_ok(), waiting < MAX_OPEN);
        if opened.is_err() {
            return;
        }
        assert!(
            self.desk.open(card.clone(), expires_at + 1).is_err(),
            "opened twice"
        );
        self.asked.push(Asked {
            card,
            shape,
            expires_at,
            truth: Truth::Open,
            ended: None,
            old_run: false,
            reported: false,
        });
    }

    fn waiting(&self) -> impl Iterator<Item = &Asked> {
        self.asked
            .iter()
            .filter(|asked| !asked.old_run && !matches!(asked.truth, Truth::Ended(_)))
    }

    /// Prefers recent questions, so that answers meet all three states.
    fn some_question(&mut self) -> Option<usize> {
        let all = self.asked.len();
        let reach = match self.random.below(100) {
            0..60 => all.min(8),
            60..85 => all.min(120),
            _ => all,
        };
        (all > 0).then(|| all - 1 - self.random.below(reach))
    }

    /// A device signs an answer. It is delivered later, perhaps never.
    fn write(&mut self) {
        let Some(index) = self.some_question() else {
            return;
        };
        let stranger = self.devices.len() - 1;
        let from = if self.random.chance(5) {
            stranger
        } else {
            self.random.below(stranger)
        };
        let level = *self.random.pick(&[Locked, Unlocked, Unlocked, Presence]);
        let asked = &self.asked[index];
        let tries = &self.shapes[asked.shape].tries;
        let offered = tries.iter().filter(|attempt| attempt.need.is_some());
        let offered: Vec<_> = offered.collect();
        let attempt = if !offered.is_empty() && self.random.chance(70) {
            *self.random.pick(&offered)
        } else {
            self.random.pick(tries)
        };
        let mut made = answer(&self.devices[from], &asked.card, level, &[]);
        made.answers.clone_from(&attempt.answers);
        made.reply = attempt.reply.map(str::to_owned);
        made.request = RequestId::from_bytes(self.random.bytes());
        made.sent_ms = self.random.next() >> 20;
        let mut merit = match attempt.need {
            None => Merit::Refused(Outcome::NotOffered),
            Some(need) if level < need => Merit::Refused(Outcome::NeedsMoreTrust),
            Some(_) => Merit::Good,
        };
        let no_key = level == Presence && self.devices[from].keys.presence.is_none();
        // One fault at most, on top of what the attempt itself deserves.
        match self.random.below(24) {
            0 => {
                made.digest = Digest::from_bytes(self.random.bytes());
                merit = Merit::Refused(Outcome::Changed);
            }
            1 => {
                // The digest of another question under this question's number.
                let other = &self.asked[self.random.below(self.asked.len())].card;
                if other.question != made.question {
                    made.digest = other.digest;
                    merit = Merit::Refused(Outcome::Changed);
                }
            }
            2 => {
                made.host = HostId::from_bytes(self.random.bytes());
                merit = Merit::Refused(Outcome::Changed);
            }
            3 => {
                made.v = 2;
                merit = Merit::Refused(Outcome::Malformed);
            }
            4 => {
                made.surface = "Phone 1".to_owned();
                merit = Merit::Refused(Outcome::Malformed);
            }
            5 => {
                // A second message under the number of an earlier press.
                if let Some(earlier) = self.letters.last() {
                    made.device = earlier.answer.device;
                    made.request = earlier.answer.request;
                    let from = earlier.from;
                    let level = made.level;
                    if level != Presence || self.devices[from].keys.presence.is_some() {
                        let answer = self.devices[from].sign(made);
                        self.letters.push(Letter {
                            answer,
                            from,
                            merit,
                        });
                    }
                }
                return;
            }
            _ => {}
        }
        let mut signed = self.devices[from].sign(made);
        let malformed = merit == Merit::Refused(Outcome::Malformed);
        match self.random.below(30) {
            0 if !malformed => {
                signed.sent_ms ^= 1;
                merit = Merit::Refused(Outcome::Unauthorized);
            }
            1 if !malformed => {
                let other = (from + 1) % self.devices.len();
                signed.device = self.devices[other].id;
                merit = Merit::Refused(Outcome::Unauthorized);
            }
            2 if !malformed && level != Presence => {
                signed.level = Presence;
                merit = Merit::Refused(Outcome::Unauthorized);
            }
            _ if no_key && !malformed => merit = Merit::Refused(Outcome::Unauthorized),
            _ => {}
        }
        let from = self
            .devices
            .iter()
            .position(|device| device.id == signed.device)
            .unwrap();
        self.letters.push(Letter {
            answer: signed,
            from,
            merit,
        });
    }

    /// Delivers a letter: mostly a new one, often one that came before.
    fn deliver(&mut self) {
        if self.letters.is_empty() {
            return;
        }
        let all = self.letters.len();
        let reach = match self.random.below(100) {
            0..70 => all.min(4),
            70..90 => all.min(40),
            _ => all,
        };
        let index = all - 1 - self.random.below(reach);
        let letter = self.letters[index].clone();
        let expected = self.verdict(&letter);
        if expected == Expected::Forgotten {
            // Whether the desk looks at the clock depends on what it remembers.
            self.expire();
        }
        let keys = self.paired[letter.from].then(|| self.devices[letter.from].keys.clone());
        let decision = self.desk.decide(&letter.answer, keys.as_ref(), self.now);
        let name = match &decision {
            Decision::Commit(commit) => {
                assert_eq!(expected, Expected::Commit, "{letter:?}");
                assert_eq!(commit.question, letter.answer.question);
                assert_eq!(commit.device, letter.answer.device);
                assert_eq!(commit.request, letter.answer.request);
                assert_eq!(commit.level, letter.answer.level);
                assert_eq!(commit.answers, letter.answer.answers);
                assert_eq!(commit.reply, letter.answer.reply);
                let commits = self.commits.entry(commit.question).or_default();
                *commits += 1;
                assert_eq!(*commits, 1, "a second answer for one question");
                "commit".to_owned()
            }
            Decision::InProgress => {
                assert_eq!(expected, Expected::InProgress);
                "in progress".to_owned()
            }
            Decision::Final(outcome) => {
                match expected {
                    Expected::Final(expected) => assert_eq!(*outcome, expected, "{letter:?}"),
                    // Too old to be promised: anything but a second hand-over.
                    Expected::Forgotten => {}
                    other => panic!("{outcome:?} instead of {other:?} for {letter:?}"),
                }
                format!("{outcome:?}")
            }
        };
        *self.tally.decisions.entry(name).or_default() += 1;
    }

    /// The model's own decision. It also does what follows from it.
    fn verdict(&mut self, letter: &Letter) -> Expected {
        let answer = &letter.answer;
        if letter.merit == Merit::Refused(Outcome::Malformed) {
            return Expected::Final(Outcome::Malformed);
        }
        let key = (answer.device, answer.request);
        let content = framed::sha256(&answer.signed_bytes());
        // Newest first: a press that was forgotten and decided again counts anew.
        let press = self.presses.iter().rev().find(|press| press.key == key);
        let is_copy = press.is_some_and(|press| press.content == content);
        let refused = letter.merit == Merit::Refused(Outcome::Unauthorized);
        // A device can be revoked after its press; a copy still hears the result.
        if !is_copy && (refused || !self.paired[letter.from]) {
            return Expected::Final(Outcome::Unauthorized);
        }
        if let Some(press) = press {
            let in_progress = press.result.is_none();
            if in_progress || self.remembered - press.at < MAX_DECIDED - MAX_OPEN {
                return match press.result {
                    _ if press.content != content => Expected::Final(Outcome::Malformed),
                    Some(result) => Expected::Final(result),
                    None => Expected::InProgress,
                };
            }
            // It may or may not still be known. Settle it by asking the desk.
            return Expected::Forgotten;
        }
        self.end_expired();
        let expected = self.asked.iter().position(|asked| {
            asked.card.question == answer.question && !asked.old_run && !self.forgotten(asked)
        });
        let outcome = match expected.map(|index| (index, self.asked[index].truth)) {
            None => Outcome::Closed(Closed::UnknownQuestion),
            Some((_, Truth::Ended(reason))) => Outcome::Closed(reason),
            Some((_, Truth::HandedOver(_))) => Outcome::Closed(Closed::Answered),
            Some((index, Truth::Open)) => match letter.merit {
                Merit::Refused(outcome) => outcome,
                Merit::Good => {
                    self.asked[index].truth = Truth::HandedOver(self.presses.len());
                    self.remember(key, content, None);
                    return Expected::Commit;
                }
            },
        };
        self.remember(key, content, Some(outcome));
        Expected::Final(outcome)
    }

    fn remember(&mut self, key: (DeviceId, RequestId), content: [u8; 32], result: Option<Outcome>) {
        self.remembered += 1;
        self.presses.push(Pressed {
            key,
            content,
            result,
            at: self.remembered,
        });
    }

    fn forgotten(&self, asked: &Asked) -> bool {
        asked
            .ended
            .is_some_and(|ended| self.ended - ended > MAX_CLOSED)
    }

    fn end(&mut self, index: usize, reason: Closed) {
        let asked = &mut self.asked[index];
        assert!(asked.ended.is_none());
        asked.truth = Truth::Ended(reason);
        asked.ended = Some(self.ended);
        self.ended += 1;
    }

    fn end_expired(&mut self) {
        for index in 0..self.asked.len() {
            let asked = &self.asked[index];
            if !asked.old_run && asked.truth == Truth::Open && self.now >= asked.expires_at {
                self.end(index, Closed::Expired);
            }
        }
    }

    fn expire(&mut self) {
        self.end_expired();
        let mut expected = Vec::new();
        for asked in &mut self.asked {
            let expired = asked.truth == Truth::Ended(Closed::Expired);
            if expired && !asked.old_run && !asked.reported {
                asked.reported = true;
                expected.push(asked.card.question);
            }
        }
        let mut told = self.desk.expire(self.now);
        expected.sort();
        told.sort();
        assert_eq!(told, expected, "every expired question is reported once");
    }

    fn settle(&mut self) {
        let handed: Vec<usize> = (0..self.asked.len())
            .filter(|index| {
                let asked = &self.asked[*index];
                !asked.old_run && matches!(asked.truth, Truth::HandedOver(_))
            })
            .collect();
        let index = if handed.is_empty() || self.random.chance(10) {
            self.some_question()
        } else {
            Some(*self.random.pick(&handed))
        };
        let Some(index) = index else { return };
        let (result, outcome, reason) = *self.random.pick(&[
            (HandOver::Applied, Outcome::Applied, Closed::Answered),
            (HandOver::Started, Outcome::Started, Closed::Answered),
            (HandOver::Lost, Outcome::Lost, Closed::AnsweredAtTerminal),
            (HandOver::Unknown, Outcome::Unknown, Closed::Withdrawn),
        ]);
        let told = self.desk.settle(&self.asked[index].card.question, result);
        match self.asked[index].truth {
            Truth::HandedOver(press) if !self.asked[index].old_run => {
                assert_eq!(told, Some(outcome));
                self.presses[press].result = Some(outcome);
                self.end(index, reason);
            }
            _ => assert_eq!(told, None),
        }
    }

    fn close(&mut self) {
        let Some(index) = self.some_question() else {
            return;
        };
        let reason = *self
            .random
            .pick(&[Closed::AnsweredAtTerminal, Closed::Withdrawn]);
        let open = !self.asked[index].old_run && self.asked[index].truth == Truth::Open;
        assert_eq!(
            self.desk.close(&self.asked[index].card.question, reason),
            open
        );
        if open {
            self.end(index, reason);
        }
    }

    fn withdraw_all(&mut self) {
        let mut expected = Vec::new();
        for index in 0..self.asked.len() {
            if !self.asked[index].old_run && self.asked[index].truth == Truth::Open {
                self.end(index, Closed::Withdrawn);
                expected.push(self.asked[index].card.question);
            }
        }
        assert_eq!(self.desk.withdraw_all(), expected);
    }

    fn revoke_or_pair(&mut self) {
        match self.paired[..3].iter().position(|paired| !paired) {
            Some(revoked) => self.paired[revoked] = true,
            None => self.paired[self.random.below(3)] = false,
        }
    }

    /// Many presses read back from the record push older ones out of memory.
    fn crowd(&mut self) {
        for _ in 0..400 {
            let device = DeviceId::from_bytes(self.random.bytes());
            let request = RequestId::from_bytes(self.random.bytes());
            self.desk
                .restore(device, request, [0; 32], Outcome::Applied);
            self.remember((device, request), [0; 32], Some(Outcome::Applied));
        }
    }

    /// The origin starts again: a new run knows no question, but every press.
    fn restart(&mut self) {
        self.desk = Desk::new();
        for asked in &mut self.asked {
            asked.old_run = true;
        }
        let known = self.presses.len().saturating_sub(MAX_DECIDED);
        for press in &mut self.presses {
            // Committed on disk, and nobody knows whether the agent took it.
            press.result.get_or_insert(Outcome::Unknown);
        }
        for press in &self.presses[known..] {
            self.desk.restore(
                press.key.0,
                press.key.1,
                press.content,
                press.result.unwrap(),
            );
        }
    }

    fn compare(&mut self) {
        let open: Vec<QuestionId> = self
            .waiting()
            .filter(|asked| asked.truth == Truth::Open)
            .map(|asked| asked.card.question)
            .collect();
        let shown: Vec<QuestionId> = self.desk.open_cards().map(|card| card.question).collect();
        assert_eq!(shown, open, "the open questions, oldest first");
        if let Some(index) = self.some_question() {
            let asked = &self.asked[index];
            let expected = match asked.truth {
                _ if asked.old_run => Some(Closed::UnknownQuestion),
                Truth::Open | Truth::HandedOver(_) => None,
                Truth::Ended(_) if self.forgotten(asked) => Some(Closed::UnknownQuestion),
                Truth::Ended(reason) => Some(reason),
            };
            assert_eq!(self.desk.closed(&asked.card.question), expected);
            assert_eq!(
                self.desk.is_open(&asked.card.question),
                !asked.old_run && asked.truth == Truth::Open
            );
        }
        let held = self.desk.held();
        assert!(held.waiting <= MAX_OPEN);
        assert!(held.closed <= MAX_CLOSED);
        assert!(held.decided <= MAX_DECIDED);
        assert!(held.unreported <= MAX_CLOSED);
        self.tally.most_waiting = self.tally.most_waiting.max(held.waiting);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expected {
    Commit,
    InProgress,
    Final(Outcome),
    Forgotten,
}

impl std::fmt::Debug for Letter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{:?} {:?}", self.merit, self.answer)
    }
}

//! Random orders of asking, answering, repeating, replacing and expiring,
//! checked by a second, much simpler account of what may happen.

use crate::{Result, stage::Device};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use yebisu_bell_core::{
    answer::{Answer, PartAnswer},
    card::{Card, Choice, Draft, Effect, Kind, Part, Reply},
    desk::{Closed, Decision, Desk, HandOver, Outcome},
    framed::sha256,
    id::{Digest, EvidenceHash, HostId, QuestionId, RequestId},
    trust::Level,
};

/// A small deterministic generator: the page passes the seed.
#[derive(Clone, Debug)]
pub struct Dice([u8; 32], usize);

impl Dice {
    pub const fn new(seed: [u8; 32]) -> Self {
        Self(seed, 0)
    }

    pub fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0; N];
        for byte in &mut out {
            if self.1 == 32 {
                self.0 = sha256(&self.0);
                self.1 = 0;
            }
            *byte = self.0[self.1];
            self.1 += 1;
        }
        out
    }

    pub fn below(&mut self, limit: u32) -> u32 {
        u32::from_be_bytes(self.bytes()) % limit.max(1)
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Tally {
    pub steps: u32,
    pub wrong: u32,
    pub outcomes: BTreeMap<&'static str, u32>,
}

fn name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Applied => "受理",
        Outcome::Started => "再開",
        Outcome::Lost => "端末が先",
        Outcome::Unknown => "結果不明",
        Outcome::Closed(Closed::Answered) => "回答済みで拒否",
        Outcome::Closed(Closed::AnsweredAtTerminal) => "端末で回答済み",
        Outcome::Closed(Closed::Expired) => "期限切れ",
        Outcome::Closed(Closed::Withdrawn) => "取り下げ済み",
        Outcome::Closed(Closed::UnknownQuestion) => "未知の質問",
        Outcome::Changed => "内容が違う",
        Outcome::NotOffered => "選べない答え",
        Outcome::NeedsMoreTrust => "確認不足",
        Outcome::Unauthorized => "署名不正",
        Outcome::Malformed => "形式不正",
        Outcome::HostUnreachable => "ホスト不通",
    }
}

fn card(dice: &mut Dice, host: HostId, now: u64) -> Result<Card> {
    let choice = |id: &str, label: &str, effect, need| Choice {
        id: id.to_owned(),
        label: label.to_owned(),
        effect,
        need,
    };
    // Only two texts, so many questions look exactly alike.
    let command = ["cargo test", "git push"][dice.below(2) as usize];
    Ok(Draft {
        question: QuestionId::from_bytes(dice.bytes()),
        host,
        host_name: "pro-dev".into(),
        agent: "claude".into(),
        place: "yebisu".into(),
        kind: Kind::Approval,
        title: "Bash".into(),
        body: command.into(),
        parts: vec![Part {
            header: String::new(),
            text: "このコマンドを実行してよいですか".into(),
            multi: false,
            custom: false,
            choices: vec![
                choice("c1", "許可", Effect::Allow, Level::Unlocked),
                choice("c2", "拒否", Effect::Deny, Level::Locked),
            ],
        }],
        reply: Reply::Unlocked,
        evidence: EvidenceHash::from_bytes(sha256(command.as_bytes())),
        asked_ms: now + 1,
        expires_ms: now + 1_000,
    }
    .finish()?)
}

/// Plays `steps` random moves against a fresh desk.
pub fn run(seed: [u8; 32], steps: u32, devices: &[&Device], stranger: &Device) -> Result<Tally> {
    let mut dice = Dice::new(seed);
    let mut desk = Desk::new();
    let mut tally = Tally::default();
    let host = HostId::from_bytes(dice.bytes());
    // The checker's own account: which questions are open, and what each said.
    let mut open: HashMap<QuestionId, (Digest, u64)> = HashMap::new();
    let mut seen: Vec<Card> = Vec::new();
    let mut sent: Vec<Answer> = Vec::new();
    let mut flying: Vec<QuestionId> = Vec::new();
    let mut taken: HashMap<QuestionId, u32> = HashMap::new();
    let mut now = 0;
    for _ in 0..steps {
        now += u64::from(dice.below(90));
        tally.steps += 1;
        match dice.below(10) {
            0 | 1 => {
                let card = card(&mut dice, host, now)?;
                desk.open(card.clone(), now + 1_000)?;
                open.insert(card.question, (card.digest, now + 1_000));
                seen.push(card);
            }
            2 => {
                if let Some(card) = pick(&mut dice, &seen)
                    && desk.close(&card.question, Closed::AnsweredAtTerminal)
                {
                    open.remove(&card.question);
                }
            }
            3 => {
                if !flying.is_empty() {
                    let at = dice.below(u32::try_from(flying.len()).unwrap_or(1)) as usize;
                    let question = flying.swap_remove(at);
                    let end = [HandOver::Applied, HandOver::Lost][dice.below(2) as usize];
                    if let Some(outcome) = desk.settle(&question, end) {
                        *tally.outcomes.entry(name(outcome)).or_default() += 1;
                    }
                }
            }
            4 if !sent.is_empty() => {
                let again = pick(&mut dice, &sent).cloned();
                if let Some(again) = again {
                    judge(
                        &mut desk,
                        &again,
                        devices,
                        now,
                        &mut open,
                        &mut flying,
                        &mut taken,
                        &mut tally,
                    );
                }
            }
            _ => {
                let Some(shown) = pick(&mut dice, &seen).cloned() else {
                    continue;
                };
                let forged = dice.below(20) == 0;
                let device = if forged {
                    stranger
                } else {
                    devices[dice.below(u32::try_from(devices.len()).unwrap_or(1)) as usize]
                };
                let level = [Level::Locked, Level::Unlocked][dice.below(2) as usize];
                let mut answer = Answer {
                    v: 1,
                    device: device.id,
                    level,
                    question: shown.question,
                    host,
                    digest: shown.digest,
                    answers: vec![PartAnswer {
                        choices: vec![["c1", "c2", "c3"][dice.below(3) as usize].to_owned()],
                        text: None,
                    }],
                    reply: None,
                    request: RequestId::from_bytes(dice.bytes()),
                    sent_ms: now,
                    surface: "storm".into(),
                    signature: String::new(),
                };
                // Sometimes the person looked at another question than the one named.
                if dice.below(12) == 0
                    && let Some(other) = pick(&mut dice, &seen)
                {
                    answer.digest = other.digest;
                }
                answer.signature = device.sign(level, &answer.signed_bytes())?;
                judge(
                    &mut desk,
                    &answer,
                    devices,
                    now,
                    &mut open,
                    &mut flying,
                    &mut taken,
                    &mut tally,
                );
                sent.push(answer);
            }
        }
    }
    Ok(tally)
}

fn pick<'a, T>(dice: &mut Dice, list: &'a [T]) -> Option<&'a T> {
    // Mostly recent ones, sometimes any: old notices stay on a screen.
    let length = u32::try_from(list.len())
        .ok()
        .filter(|length| *length > 0)?;
    let back = if dice.below(4) == 0 {
        dice.below(length)
    } else {
        dice.below(length.min(4))
    };
    list.get((length - 1 - back) as usize)
}

#[expect(clippy::too_many_arguments, reason = "one step of the loop above")]
fn judge(
    desk: &mut Desk,
    answer: &Answer,
    devices: &[&Device],
    now: u64,
    open: &mut HashMap<QuestionId, (Digest, u64)>,
    flying: &mut Vec<QuestionId>,
    taken: &mut HashMap<QuestionId, u32>,
    tally: &mut Tally,
) {
    let keys = devices
        .iter()
        .find(|device| device.id == answer.device)
        .map(|device| device.keys());
    match desk.decide(answer, keys.as_ref(), now) {
        Decision::Commit(commit) => {
            let right = open
                .remove(&commit.question)
                .is_some_and(|(digest, until)| digest == answer.digest && now < until)
                && keys.is_some()
                && commit.question == answer.question;
            let times = taken.entry(commit.question).or_default();
            *times += 1;
            if !right || *times > 1 {
                tally.wrong += 1;
            }
            flying.push(commit.question);
        }
        Decision::Final(outcome) => *tally.outcomes.entry(name(outcome)).or_default() += 1,
        Decision::InProgress => *tally.outcomes.entry("処理中の再送").or_default() += 1,
    }
}

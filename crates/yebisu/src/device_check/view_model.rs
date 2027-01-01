//! What the card says, without how it looks: made from the session at every
//! poll and compared, so the app draws again only when something changed.
//! The owner reads Japanese.
use super::{
    runner::Drawn,
    runner_step::{Phase, Run},
};
use std::collections::BTreeSet;
use yebisu_check::{
    catalog::{self, Catalog, Gesture, Need, Source},
    checks::Verdict,
    result::{ItemResult, Status, items},
    session::{ClaimProgress, Saved, Standing},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Card {
    Start(Start),
    Setup(Setup),
    Step(Step),
    Summary(Summary),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Start {
    /// Whether the buttons that begin a session work yet.
    pub(super) ready: bool,
    pub(super) about: String,
    /// The line under 「続きから」; `None` without an unfinished session.
    pub(super) unfinished: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Setup {
    pub(super) drawn: Drawn,
    pub(super) title: String,
    pub(super) lines: Vec<String>,
    pub(super) needs: Vec<&'static str>,
    /// Gestures and planned minutes of this stage.
    pub(super) gestures: usize,
    pub(super) minutes: u32,
    pub(super) place: Place,
}

/// How far the session is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(super) done: usize,
    pub(super) all: usize,
    pub(super) minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(super) drawn: Drawn,
    pub(super) stage: String,
    pub(super) title: String,
    pub(super) needs: Vec<&'static str>,
    pub(super) steps: Vec<String>,
    pub(super) text: Option<String>,
    pub(super) claims: Vec<Claim>,
    pub(super) questions: Vec<Question>,
    pub(super) turn: Turn,
    /// Nobody has to do anything: it ends by itself.
    pub(super) alone: bool,
    pub(super) attempt: u32,
    pub(super) place: Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    /// The app arranges the gesture; the owner waits.
    Preparing,
    /// The owner's hands.
    Open,
    /// Everything was seen; the gesture closes by itself.
    Settled,
    Failed,
    /// The app could not arrange it.
    Broken(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Claim {
    pub(super) say: String,
    pub(super) state: State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Waiting,
    Seen,
    Wrong(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub(super) id: String,
    pub(super) ask: String,
    pub(super) choices: Vec<Choice>,
    /// An answer stays until the gesture is repeated.
    pub(super) answered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) chosen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Summary {
    pub(super) passed: usize,
    pub(super) failed: usize,
    pub(super) not_observed: usize,
    pub(super) not_possible: usize,
    /// The gestures that hold a failure, by title, with the claim and why.
    pub(super) failures: Vec<(String, String)>,
}

/// Why the owner cannot do a gesture or a stage now. The words are the
/// result's reason, as the page shows it.
pub(super) const REASONS: [&str; 4] = [
    "必要な機器が手元にない",
    "今の環境ではできない",
    "やり方がわからない",
    "今日は時間がない",
];
/// The reason of a gesture the app could not arrange.
pub(super) const BROKEN: &str = "アプリ側の準備ができなかった";

fn minutes(seconds: u32) -> u32 {
    seconds.div_ceil(60)
}

fn need(need: Need) -> &'static str {
    match need {
        Need::HardwareKeyboard => "外付けキーボード",
        Need::NoHardwareKeyboard => "外付けキーボードなし（外しておく）",
        Need::Trackpad => "トラックパッド",
        Need::Pencil => "Apple Pencil",
        Need::JapaneseInput => "日本語入力",
        Need::OtherInput => "日本語以外の変換入力（中国語など）",
        Need::StageManager => "ステージマネージャ",
        Need::Host => "準備した使い捨てホスト",
        Need::UniversalClipboard => "同じApple Accountの別の機器",
        Need::ExternalDisplay => "外部ディスプレイ",
        Need::IpadMini => "iPad mini",
        Need::Mac => "Mac",
    }
}

/// The unfinished session the start page offers.
pub(super) struct Left<'a> {
    pub(super) saved: &'a Saved,
    /// This very build recorded it.
    pub(super) same_build: bool,
    /// The app ended by itself in the middle of a gesture.
    pub(super) crashed: bool,
}

impl Start {
    pub(super) fn new(
        catalog: Option<&Catalog>,
        unfinished: Option<Left<'_>>,
        ready: bool,
    ) -> Self {
        let (gestures, seconds) = catalog.map_or((0, 0), |catalog| {
            (catalog.gestures.len(), catalog.seconds())
        });
        let about = if gestures == 0 {
            "このビルドには確認の手順が入っていません。".to_owned()
        } else {
            format!(
                "全部で{gestures}個の操作、約{}分です。途中でやめても続きから再開できます。",
                minutes(seconds)
            )
        };
        let unfinished = catalog.zip(unfinished).map(|(catalog, left)| {
            let done = catalog
                .gestures
                .iter()
                .position(|gesture| gesture.id == left.saved.gesture)
                .unwrap_or(0);
            let seconds: u32 = catalog
                .gestures
                .iter()
                .skip(done)
                .map(|gesture| gesture.seconds)
                .sum();
            let build = if left.same_build {
                ""
            } else {
                "ビルドが変わったので、別の記録になります。"
            };
            let end = if left.crashed && left.same_build {
                "前回は操作の途中でアプリが自分で終了しました。その操作は失敗として残ります。"
            } else {
                ""
            };
            format!(
                "{done}個まで済み、残り約{}分です。{build}{end}",
                minutes(seconds)
            )
        });
        Self {
            ready,
            about,
            unfinished,
        }
    }
}

/// The card of a running session; its summary once no gesture is left.
pub(super) fn card(run: &Run) -> Option<Card> {
    let Some(gesture) = run.gesture() else {
        return Some(Card::Summary(summary(run)));
    };
    let catalog = run.session.catalog();
    let stage = catalog.stage(&gesture.stage)?;
    let (done, all) = run.session.position();
    let place = Place {
        done,
        all,
        minutes: minutes(run.session.seconds_left()),
    };
    if run.phase == Phase::Setup {
        let rest: Vec<&Gesture> = catalog
            .gestures
            .iter()
            .skip(done)
            .filter(|other| other.stage == gesture.stage)
            .collect();
        return Some(Card::Setup(Setup {
            drawn: run.drawn(),
            title: stage.title.clone(),
            lines: stage.setup.clone(),
            needs: stage.needs.iter().copied().map(need).collect(),
            gestures: rest.len(),
            minutes: minutes(rest.iter().map(|gesture| gesture.seconds).sum()),
            place,
        }));
    }
    Some(Card::Step(step(run, gesture, stage.title.clone(), place)))
}

fn step(run: &Run, gesture: &Gesture, stage: String, place: Place) -> Step {
    let turn = match &run.phase {
        Phase::Preparing | Phase::Setup => Turn::Preparing,
        Phase::Broken(why) => Turn::Broken(why.clone()),
        Phase::Doing => match *run.standing() {
            Standing::Failed => Turn::Failed,
            Standing::Settled => Turn::Settled,
            Standing::Open | Standing::Finished => Turn::Open,
        },
    };
    // Before the owner's turn nothing is evidence, so nothing is shown as it.
    let judged = matches!(run.phase, Phase::Doing | Phase::Broken(_));
    let questions: Vec<Question> = gesture
        .questions
        .iter()
        .map(|question| {
            let answer = run.answers.get(&question.id);
            Question {
                id: question.id.clone(),
                ask: question.ask.clone(),
                answered: answer.is_some(),
                choices: question
                    .choices
                    .iter()
                    .map(|choice| Choice {
                        id: choice.id.clone(),
                        label: choice.label.clone(),
                        chosen: answer == Some(&choice.id),
                    })
                    .collect(),
            }
        })
        .collect();
    let claims = run
        .session
        .progress()
        .into_iter()
        .zip(&gesture.claims)
        .map(|(progress, claim)| claim_line(progress, claim, judged, &questions))
        .collect();
    Step {
        drawn: run.drawn(),
        stage,
        title: gesture.title.clone(),
        needs: gesture.needs.iter().copied().map(need).collect(),
        steps: gesture.steps.clone(),
        text: gesture.text.clone(),
        claims,
        questions,
        turn,
        alone: gesture.alone,
        attempt: run.session.attempt(),
        place,
    }
}

fn claim_line(
    progress: ClaimProgress,
    claim: &catalog::Claim,
    judged: bool,
    questions: &[Question],
) -> Claim {
    let asked: Vec<&Question> = questions
        .iter()
        .filter(|question| {
            let mut checks = claim.every_check();
            checks.any(|check| check.question().is_some_and(|(id, _)| id == question.id))
        })
        .collect();
    let state = match progress.verdict {
        _ if !judged => State::Waiting,
        // Why it cannot be decided may name what would be the right answer.
        Verdict::Pending | Verdict::Undecided { .. } => State::Waiting,
        Verdict::Pass => State::Seen,
        // The owner's own words say more than the choice's id.
        Verdict::Fail { why, .. } if progress.source == Source::Eye => {
            let answers: Vec<&str> = asked
                .iter()
                .flat_map(|question| &question.choices)
                .filter(|choice| choice.chosen)
                .map(|choice| choice.label.as_str())
                .collect();
            State::Wrong(if answers.is_empty() {
                why
            } else {
                format!("答え：{}", answers.join("、"))
            })
        }
        Verdict::Fail { why, .. } => State::Wrong(why),
    };
    // What the claim says is the right answer: it stays unsaid until the
    // owner has given one.
    let say = if state == State::Waiting && !asked.is_empty() {
        let asks: Vec<&str> = asked.iter().map(|question| question.ask.as_str()).collect();
        format!("質問への答え：{}", asks.join("、"))
    } else {
        progress.say
    };
    Claim { say, state }
}

fn summary(run: &Run) -> Summary {
    let claims = run.session.results();
    let items = items(claims);
    let count = |status| {
        items
            .iter()
            .filter(|item: &&ItemResult| item.status == status)
            .count()
    };
    let title = |id: &str| {
        run.session
            .catalog()
            .gestures
            .iter()
            .find(|gesture| gesture.id == id)
            .map_or_else(|| id.to_owned(), |gesture| gesture.title.clone())
    };
    let failed: BTreeSet<&str> = items
        .iter()
        .filter(|item| item.status == Status::Fail)
        .map(|item| item.item.as_str())
        .collect();
    let mut failures: Vec<(String, String)> = Vec::new();
    for claim in claims.iter().filter(|claim| {
        claim.status == Status::Fail
            && claim
                .items
                .iter()
                .any(|item| failed.contains(item.as_str()))
    }) {
        let line = match claim.source {
            // Its reason names the choice only by its id.
            Source::Eye => claim.say.clone(),
            Source::Hand | Source::Auto => format!("{}：{}", claim.say, claim.why),
        };
        let line = (title(&claim.gesture), line);
        if !failures.contains(&line) {
            failures.push(line);
        }
    }
    Summary {
        passed: count(Status::Pass),
        failed: count(Status::Fail),
        not_observed: count(Status::NotObserved),
        not_possible: count(Status::NotPossible),
        failures,
    }
}

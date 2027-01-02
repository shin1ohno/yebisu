//! What the card says, without how it looks: made from the session at every
//! poll and compared, so the app draws again only when something changed.
//! The owner reads Japanese.
use super::{
    runner::Drawn,
    runner_step::{Phase, Run},
    view_words::{plainly, record_says},
};
use std::collections::BTreeSet;
use yebisu_check::{
    catalog::{self, Act, Catalog, Gesture, Need, Planned, Source},
    checks::{Check, Note, OWNER_SAW, Verdict},
    event::{Pointer, Rect},
    result::{ClaimResult, ItemResult, NOT_REACHED, Status, failures, items, left_open},
    session::{ClaimProgress, Session, Standing, Unsettled},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Card {
    Start(Start),
    /// The owner has the terminal back. One line on a pill, which leads to the
    /// start page.
    Paused(String),
    Setup(Setup),
    Step(Step),
    Summary(Summary),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Start {
    /// Whether the buttons that begin a session work yet.
    pub(super) ready: bool,
    pub(super) about: String,
    /// Further sessions for this device.
    pub(super) others: Vec<Offer>,
    pub(super) unfinished: Option<Rest>,
}

/// A session with a button of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) about: String,
}

/// An unfinished session on the start page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rest {
    /// The line under 「続きから」.
    pub(super) line: String,
    /// The owner paused it in this process, so the page can be left for the
    /// terminal and opened again.
    pub(super) paused: bool,
    pub(super) done: usize,
    /// What is recorded as not reached when it ends here.
    pub(super) ahead: usize,
    pub(super) failures: Failures,
}

/// What can be done again, by gesture and in the order of the session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Failures {
    /// What failed.
    pub(super) all: Vec<Failure>,
    /// What could not be done, or was not seen.
    pub(super) open: Vec<Failure>,
    /// The gesture that was done last, also when it passed: a finger that slipped
    /// onto an answer has no other way back.
    pub(super) last: Option<Failure>,
    /// This build recorded them, so the gestures can be done again.
    pub(super) redo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(super) gesture: String,
    pub(super) title: String,
    /// Each claim with the recorded reason, or the owner's.
    pub(super) lines: Vec<String>,
    /// The title of an earlier gesture without which this one settles nothing.
    pub(super) waits_for: Option<String>,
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
    /// What a button of the page copies for another app.
    pub(super) copy: Option<String>,
    pub(super) place: Place,
}

/// How far the session is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// Gestures behind the session, also while it is back at one of them.
    pub(super) done: usize,
    pub(super) all: usize,
    /// Of the planned time, in percent.
    pub(super) percent: u32,
    /// Left at the owner's own pace.
    pub(super) minutes: u32,
    /// The running gesture was done before.
    pub(super) back: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub(super) drawn: Drawn,
    pub(super) stage: String,
    pub(super) title: String,
    pub(super) needs: Vec<&'static str>,
    pub(super) steps: Vec<String>,
    /// The step that comes next, where the record tells.
    pub(super) at: Option<usize>,
    /// What a cycle asks for now.
    pub(super) round: Option<Round>,
    /// Lines that stand only for a while, and the places that have a ring, in
    /// hundredths of a point of the iPad's.
    pub(super) hints: Vec<String>,
    pub(super) rings: Vec<[i32; 4]>,
    pub(super) text: Option<String>,
    pub(super) claims: Vec<Claim>,
    pub(super) questions: Vec<Question>,
    pub(super) turn: Turn,
    /// The hand does something in this gesture, so it can be without effect.
    pub(super) hand: bool,
    /// Nobody has to do anything: it ends by itself.
    pub(super) alone: bool,
    pub(super) attempt: u32,
    pub(super) place: Place,
}

impl Step {
    /// A round of a cycle has failed, and the card still asks for the others.
    pub(super) fn goes_on_failed(&self) -> bool {
        self.turn == Turn::Failed && self.round.is_some()
    }
}

/// The next motion of a cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Round {
    /// The key, or the characters to begin and to end at.
    pub(super) sign: String,
    /// What to select with.
    pub(super) by: Option<&'static str>,
    pub(super) left: usize,
    /// The app is through with its part.
    pub(super) ready: bool,
    /// The cells of the first and the last mark, by row and column.
    pub(super) marks: Option<[(u16, u16); 2]>,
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
    /// Nothing is wrong, and this attempt cannot be settled any more.
    Unsettled(Unsettled),
    /// The app could not arrange it.
    Broken(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Claim {
    pub(super) say: String,
    pub(super) state: State,
    /// What it wrote down, which says nothing about whether that is right.
    pub(super) notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Waiting,
    Seen,
    /// It only had to be written down.
    Recorded,
    Wrong(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub(super) id: String,
    pub(super) ask: String,
    pub(super) choices: Vec<Choice>,
    /// An answer stays until the gesture is repeated.
    pub(super) answered: bool,
    /// It is about a moment.
    pub(super) passes: bool,
    pub(super) drawing: Option<Drawing>,
}

/// A picture that a question compares with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Drawing {
    Sample,
    /// Rectangles in hundredths of a point, as they lay to each other.
    Boxes(Vec<[i32; 4]>),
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
    /// Settled by a value that was written down, which is no pass.
    pub(super) recorded: usize,
    pub(super) failed: usize,
    pub(super) not_observed: usize,
    /// The session ended before their gesture.
    pub(super) not_reached: usize,
    pub(super) not_possible: usize,
    pub(super) failures: Failures,
    /// Whether the buttons that do a gesture again work yet.
    pub(super) ready: bool,
}

/// Why the owner cannot do a gesture or a stage now. The words are the
/// result's reason, as the page shows it.
pub(super) const REASONS: [&str; 4] = [
    "必要な機器が手元にない",
    "今の環境ではできない",
    "やり方がわからない",
    "今日は時間がない",
];
/// What stands before the owner's own answer where that was the failure.
pub(super) const ANSWERED: &str = "答え：";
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
    pub(super) session: &'a Session,
    /// This very build recorded it.
    pub(super) same_build: bool,
    /// The app ended by itself in the middle of a gesture.
    pub(super) crashed: bool,
    pub(super) paused: bool,
}

/// Whether the app itself puts something on the pasteboard.
fn copies(catalog: &Catalog) -> bool {
    let mut gestures = catalog.gestures.iter();
    gestures.any(|gesture| {
        let mut acts = gesture.acts();
        acts.any(|act| matches!(act, Act::CopyText { .. } | Act::CopyImage { .. }))
    })
}

impl Start {
    /// `offered` are the sessions for this device.
    pub(super) fn new(offered: &[&Planned], unfinished: Option<Left<'_>>, ready: bool) -> Self {
        let long = |catalog: &Catalog| {
            let (gestures, minutes) = (catalog.gestures.len(), minutes(catalog.seconds()));
            format!("{gestures}個の操作、約{minutes}分です。")
        };
        let about = match offered {
            [] => "このビルドには、この機器の確認の手順が入っていません。".to_owned(),
            [first, others @ ..] => {
                // iPadOS would ask before yebisu could keep what is there.
                let copies = if offered.iter().any(|one| copies(&one.catalog)) {
                    "クリップボードの中身は入れ替わり、元に戻りません。"
                } else {
                    ""
                };
                let which = if others.is_empty() {
                    "全部で".to_owned()
                } else {
                    format!("「{}」は", first.title)
                };
                format!(
                    "{which}{}途中でやめても続きから再開できます。{copies}",
                    long(&first.catalog)
                )
            }
        };
        let others = offered.iter().skip(1).map(|one| Offer {
            id: one.catalog.id.clone(),
            title: one.title.clone(),
            about: long(&one.catalog),
        });
        Self {
            ready,
            others: others.collect(),
            about,
            unfinished: unfinished.map(Rest::new),
        }
    }

    pub(super) fn is_paused(&self) -> bool {
        self.unfinished.as_ref().is_some_and(|rest| rest.paused)
    }

    /// What the pill says while the owner uses the terminal.
    pub(super) fn resting(&self) -> String {
        let rest = self.unfinished.as_ref();
        let (done, ahead) = rest.map_or((0, 0), |rest| (rest.done, rest.ahead));
        format!("確認を続ける · {done}/{}", done + ahead)
    }
}

impl Rest {
    fn new(left: Left<'_>) -> Self {
        let place = place(left.session);
        let build = if left.same_build {
            ""
        } else {
            "ビルドが変わったので、前の記録を終えて、別の記録で続けます。"
        };
        let end = if left.crashed {
            "前回は操作の途中でアプリが自分で終了しました。その操作は失敗として残ります。"
        } else {
            ""
        };
        Self {
            line: format!(
                "{}個まで済み、残り約{}分です。{build}{end}",
                place.done, place.minutes
            ),
            paused: left.paused,
            done: place.done,
            ahead: place.all - place.done,
            failures: Failures::of(left.session, left.same_build),
        }
    }
}

impl Failures {
    fn of(session: &Session, redo: bool) -> Self {
        let found = failures(session.results());
        let (mut all, mut open, mut last) = (Vec::new(), Vec::new(), None);
        // What nobody came to has no attempt.
        let mut tried = session.results().iter().filter(|claim| claim.attempt > 0);
        let latest = tried.next_back().map(|claim| &claim.gesture);
        for gesture in &session.catalog().gestures {
            let entry = |lines| Failure {
                gesture: gesture.id.clone(),
                title: gesture.title.clone(),
                lines,
                waits_for: session.waits_for(gesture).map(|one| one.title.clone()),
            };
            let mine = || found.iter().filter(|claim| claim.gesture == gesture.id);
            // An earlier attempt often failed for the same.
            let attempt = mine().map(|claim| claim.attempt).max();
            let lines: Vec<String> = mine()
                .filter(|claim| Some(claim.attempt) == attempt)
                .map(|claim| reason(gesture, claim))
                .collect();
            if !lines.is_empty() {
                all.push(entry(lines));
            } else if !redo {
                // Another build cannot do it again.
            } else if let Some(why) = undone(session.results(), &gesture.id) {
                open.push(entry(vec![why]));
            } else if latest == Some(&gesture.id) {
                last = Some(entry(Vec::new()));
            }
        }
        Self {
            all,
            open,
            last,
            redo,
        }
    }

    /// All of them, as the page lists them.
    #[cfg(test)]
    pub(super) fn every(&self) -> impl Iterator<Item = &Failure> {
        self.all.iter().chain(&self.open).chain(&self.last)
    }
}

/// Why a gesture that did not fail has an item without a result: the owner's reason,
/// or that it was not seen. Which claims these are stays unsaid, because their
/// questions may still be asked.
fn undone(results: &[ClaimResult], gesture: &str) -> Option<String> {
    let tried = results.iter().filter(|claim| claim.attempt > 0);
    let tried: Vec<ClaimResult> = tried.cloned().collect();
    let open = left_open(gesture, &tried).into_iter().next()?;
    Some(match open.status {
        Status::NotPossible => open.why,
        _ => "見られなかった".to_owned(),
    })
}

/// A failed claim with why, as it was recorded. An answer is named by the words
/// the owner chose.
fn reason(gesture: &Gesture, claim: &ClaimResult) -> String {
    let choices = gesture.questions.iter().flat_map(|one| &one.choices);
    let label = claim
        .why
        .strip_prefix(OWNER_SAW)
        .and_then(|saw| choices.into_iter().find(|choice| choice.id == saw));
    match label {
        Some(choice) => format!("{}：答えは「{}」", claim.say, choice.label),
        None => format!(
            "{}：{}（{}）",
            claim.say,
            plainly(&claim.why),
            record_says(&claim.why)
        ),
    }
}

/// How far a session is, counted in gestures and in planned time.
pub(super) fn place(session: &Session) -> Place {
    let (done, all) = (session.behind(), session.catalog().gestures.len());
    let (left, planned) = (session.seconds_left(), session.catalog().seconds());
    Place {
        done,
        all,
        percent: 100 - (left * 100).div_ceil(planned.max(1)).min(100),
        minutes: minutes(session.at_own_pace(left)),
        back: session.is_back(),
    }
}

/// The card of a running session.
pub(super) fn card(run: &Run) -> Option<Card> {
    let gesture = run.gesture()?;
    let catalog = run.session.catalog();
    let stage = catalog.stage(&gesture.stage)?;
    let place = place(&run.session);
    if run.phase == Phase::Setup {
        let rest: Vec<&Gesture> = catalog
            .gestures
            .iter()
            .skip(run.session.position().0)
            .take(if run.session.is_back() { 1 } else { usize::MAX })
            .filter(|other| other.stage == gesture.stage)
            .collect();
        let planned = rest.iter().map(|gesture| gesture.seconds).sum();
        return Some(Card::Setup(Setup {
            drawn: run.drawn(),
            title: stage.title.clone(),
            lines: stage.setup.clone(),
            needs: stage.needs.iter().copied().map(need).collect(),
            gestures: rest.len(),
            minutes: minutes(run.session.at_own_pace(planned)),
            copy: stage.copy.clone(),
            place,
        }));
    }
    Some(Card::Step(step(run, gesture, stage.title.clone(), place)))
}

fn step(run: &Run, gesture: &Gesture, stage: String, place: Place) -> Step {
    let turn = match &run.phase {
        Phase::Preparing | Phase::Setup => Turn::Preparing,
        Phase::Broken(why) => Turn::Broken(why.clone()),
        Phase::Doing => match run.standing() {
            Standing::Failed => Turn::Failed,
            Standing::Settled => Turn::Settled,
            open @ (Standing::Open | Standing::Finished) => {
                let why = run.session.unsettled(open);
                why.map_or(Turn::Open, Turn::Unsettled)
            }
        },
    };
    // Before the owner's turn nothing is evidence, so nothing is shown as it.
    let judged = matches!(run.phase, Phase::Doing | Phase::Broken(_));
    let hints = if run.phase == Phase::Doing {
        run.session.hints()
    } else {
        Vec::new()
    };
    let every: Vec<Question> = gesture
        .questions
        .iter()
        .map(|question| {
            let answer = run.session.answered(&question.id);
            Question {
                id: question.id.clone(),
                ask: question.ask.clone(),
                answered: answer.is_some(),
                passes: question.when.is_some(),
                drawing: drawing(run, question),
                choices: question
                    .choices
                    .iter()
                    .map(|choice| Choice {
                        id: choice.id.clone(),
                        label: choice.label.clone(),
                        chosen: answer == Some(choice.id.as_str()),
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
        .map(|(progress, claim)| claim_line(progress, claim, judged, &every))
        .collect();
    // A question about a moment is on the card only while that lasts.
    let asked = run.session.asked();
    let asked = |question: &Question| asked.iter().any(|one| one.id == question.id);
    let questions = every.iter().filter(|one| asked(one)).cloned().collect();
    Step {
        drawn: run.drawn(),
        stage,
        title: gesture.title.clone(),
        needs: gesture.needs.iter().copied().map(need).collect(),
        steps: gesture.steps.iter().map(|step| step.say.clone()).collect(),
        at: judged.then(|| run.session.step()).flatten(),
        round: judged.then(|| round(&run.session)).flatten(),
        hints: {
            let says = hints.iter().filter(|hint| !hint.say.is_empty());
            says.map(|hint| hint.say.clone()).collect()
        },
        rings: {
            let places = hints
                .iter()
                .filter_map(|hint| run.painted(hint.at.as_ref()?));
            places.map(hundredths).collect()
        },
        text: gesture.text.clone(),
        claims,
        questions,
        turn,
        hand: gesture
            .claims
            .iter()
            .any(|claim| claim.source != Source::Auto),
        alone: gesture.alone,
        attempt: run.session.attempt(),
        place,
    }
}

fn round(session: &Session) -> Option<Round> {
    let asked = session.asked_round()?;
    Some(Round {
        sign: asked.sign,
        by: asked.by.map(|by| match by {
            Pointer::Finger => "指で",
            Pointer::Pencil => "Apple Pencil で",
            Pointer::Trackpad | Pointer::Synthetic => "トラックパッドで",
        }),
        left: asked.left,
        ready: asked.ready,
        marks: asked.marks.filter(|_| asked.ready),
    })
}

/// The parts that are known yet, moved to the corner of a picture of their own.
fn drawing(run: &Run, question: &catalog::Question) -> Option<Drawing> {
    let parts = match question.drawing.as_ref()? {
        catalog::Drawing::Sample => return Some(Drawing::Sample),
        catalog::Drawing::Parts(parts) => parts,
    };
    let places: Vec<Rect> = parts.iter().filter_map(|part| run.painted(part)).collect();
    let left = places.iter().map(|rect| rect.x).reduce(f32::min)?;
    let top = places.iter().map(|rect| rect.y).reduce(f32::min)?;
    let boxes = places.iter().map(|rect| {
        hundredths(Rect {
            x: rect.x - left,
            y: rect.y - top,
            ..*rect
        })
    });
    Some(Drawing::Boxes(boxes.collect()))
}

/// A card is compared with the one before it, and nobody sees a finer difference.
fn hundredths(rect: Rect) -> [i32; 4] {
    [rect.x, rect.y, rect.w, rect.h].map(|side| (side * 100.).round() as i32)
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
        Verdict::Pass if claim.checks.iter().all(only_notes) => State::Recorded,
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
                format!("{ANSWERED}{}", answers.join("、"))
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
    let notes = (judged && !progress.notes.is_empty()).then(|| recorded(&progress.notes, &asked));
    Claim { say, state, notes }
}

fn only_notes(check: &Check) -> bool {
    match check {
        Check::Noted { .. } => true,
        Check::During { checks, .. } | Check::InRound { checks, .. } => {
            checks.iter().all(only_notes)
        }
        _ => false,
    }
}

/// The values as they are in the record. Each has its name only where there are
/// several: the claim says what a single one is about.
fn recorded(notes: &[Note], asked: &[&Question]) -> String {
    let value = |note: &Note| {
        let choices = asked.iter().flat_map(|question| &question.choices);
        match &note.value {
            serde_json::Value::String(text) if text == "none" => "なし".to_owned(),
            serde_json::Value::String(text) => choices
                .into_iter()
                .find(|choice| choice.chosen && choice.id == *text)
                .map_or_else(|| text.clone(), |choice| choice.label.clone()),
            value => match value["times"].as_u64() {
                Some(times) => format!("{times}回"),
                None => value.to_string(),
            },
        }
    };
    let values: Vec<String> = notes
        .iter()
        .map(|note| match notes {
            [_] => value(note),
            _ => format!("{}：{}", note.name, value(note)),
        })
        .collect();
    format!("記録した値：{}", values.join("、"))
}

/// What a session that ended leaves. `redo` as in [`Failures`].
pub(super) fn summary(session: &Session, redo: bool) -> Summary {
    let items = items(session.results());
    let gestures = session.catalog().gestures.iter();
    let judged: BTreeSet<&String> = gestures
        .flat_map(|gesture| &gesture.claims)
        .filter(|claim| !claim.checks.iter().all(only_notes))
        .flat_map(|claim| &claim.items)
        .collect();
    let passes = items.iter().filter(|item| item.status == Status::Pass);
    let recorded = passes.filter(|item| !judged.contains(&item.item)).count();
    let count = |status| {
        items
            .iter()
            .filter(|item: &&ItemResult| item.status == status)
            .count()
    };
    let not_reached = items.iter().filter(|item| item.why == NOT_REACHED).count();
    Summary {
        passed: count(Status::Pass) - recorded,
        recorded,
        failed: count(Status::Fail),
        not_observed: count(Status::NotObserved) - not_reached,
        not_reached,
        not_possible: count(Status::NotPossible),
        failures: Failures::of(session, redo),
        ready: false,
    }
}

//! An hour in which the owner keeps breaking off. At places that a seed chooses, in
//! the middle of a word or between two taps, the hand lets go and does something
//! else: pauses, looks at another app, skips, says that nothing happened, or the
//! app ends. Afterwards it does what the card asks for. In the end every claim has
//! passed, each attempt is in the record once, and the owner has everything back.
//! `YEBISU_HAND_SEED=7 cargo test -p yebisu hand_tests::interrupted` plays another
//! hour.
use super::{
    act, alone, hands,
    ipad::Stopped,
    session::{Hand, OWNERS, Player, card},
};
use crate::device_check::{
    practice,
    runner::Press,
    store::{EVENTS, OWNER, RESULTS, STATE},
    view_model::{Card, Turn},
};
use gpui::TestAppContext;
use std::{
    collections::BTreeSet,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};
use yebisu_check::{
    catalog::{Catalog, Gesture},
    event::parse_record,
    result::{ClaimResult, Status, items},
};

/// SplitMix64: the same hour for the same seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % end as u64) as usize
    }
}

#[derive(Clone, Copy, Debug)]
enum Break {
    Again,
    Pause,
    /// Pause, use the terminal, and come back to the page.
    Rest,
    Home,
    Nothing,
    Cannot,
    /// The app is swiped away.
    Swipe,
    Crash,
    /// Out of the way, and back.
    Pill,
    Turned,
}

const BREAKS: [Break; 10] = [
    Break::Again,
    Break::Pause,
    Break::Rest,
    Break::Home,
    Break::Nothing,
    Break::Cannot,
    Break::Swipe,
    Break::Crash,
    Break::Pill,
    Break::Turned,
];

/// The attempt is spoilt, so the owner does the gesture once more.
fn again(hand: &mut Hand<'_>) {
    hand.reads_card();
    if matches!(card(&mut hand.ipad), Some(Card::Step(step)) if step.turn != Turn::Preparing) {
        // Where the settings leave it no room the card is a pill, which opens it.
        if !hand.offers("device-check-again") && hand.offers("device-check-pill") {
            hand.finger_on("device-check-pill");
        }
        hand.finger_on("device-check-again");
    }
}

/// From the start page on with the session.
fn goes_on(hand: &mut Hand<'_>) {
    hand.page_ready();
    hand.finger_on("device-check-continue");
}

fn breaks_off(hand: &mut Hand<'_>, how: Break) {
    hand.ipad.let_go();
    match how {
        Break::Again => again(hand),
        Break::Pause => {
            hand.finger_on("device-check-pause");
            goes_on(hand);
        }
        Break::Rest => {
            hand.finger_on("device-check-pause");
            hand.page_ready();
            gives_back(hand);
            hand.finger_on("device-check-normal");
            hand.ipad.wait(2000);
            hand.finger_on("device-check-pill");
            goes_on(hand);
        }
        Break::Home => {
            hand.ipad.leave();
            hand.ipad.wait(3000);
            hand.ipad.come_back();
            again(hand);
        }
        Break::Nothing => {
            hand.reads_card();
            let open = matches!(card(&mut hand.ipad),
                Some(Card::Step(step)) if step.turn == Turn::Open && step.hand);
            if open {
                hand.finger_on("device-check-nothing");
            }
            again(hand);
        }
        Break::Cannot => {
            hand.finger_on("device-check-cannot");
            // The gesture may have closed by itself while the hand was on its way.
            if hand.offers("device-check-reason-1") {
                hand.finger_on("device-check-reason-1");
            }
        }
        Break::Swipe | Break::Crash => {
            if matches!(how, Break::Swipe) {
                hand.ipad.leave();
            }
            hand.files_written();
            hand.open_again();
            goes_on(hand);
        }
        Break::Pill => {
            hand.finger_on("device-check-shrink");
            hand.finger_on("device-check-pill");
            again(hand);
        }
        Break::Turned => {
            for _ in 0..2 {
                // Without a host, or under a sheet, no terminal follows. The gesture may
                // have been the last one, and over with the first turn.
                let follows = |this: &crate::app::Smoke| this.terminal.open && !this.input_modal();
                if hand.ipad.app(|this, _, _| follows(this)) {
                    hand.ipad.turn();
                }
            }
            again(hand);
        }
    }
    // What the input method still composes was none of the owner's wishes.
    hand.ipad.notice_drop();
    if hand.ipad.composing.is_some() {
        hand.ipad.cancel();
    }
}

/// The same before the hand's turn: on a stage's setup page, or right after it, while
/// the app arranges the first gesture.
fn breaks_off_early(hand: &mut Hand<'_>, dice: &mut Dice) -> Option<String> {
    hand.ipad.settles("the next card", |ipad| {
        matches!(card(ipad), Some(Card::Setup(_) | Card::Summary(_)))
            || matches!(card(ipad), Some(Card::Step(step)) if step.turn != Turn::Preparing)
    });
    if !matches!(card(&mut hand.ipad), Some(Card::Setup(_))) {
        return None;
    }
    let arranging = dice.below(2) == 0;
    if arranging {
        hand.finger_on("device-check-ready");
    }
    let how = match dice.below(4) {
        0 => Break::Swipe,
        1 => Break::Crash,
        2 if !arranging => Break::Pause,
        3 if !arranging => {
            hand.finger_on("device-check-skip-stage");
            hand.finger_on("device-check-reason-3");
            return Some("skips a stage".into());
        }
        _ => return None,
    };
    breaks_off(hand, how);
    Some(format!("{how:?} before the turn, arranging {arranging}"))
}

/// Nothing of the session is left in the app or beside its files.
#[track_caller]
fn gives_back(hand: &mut Hand<'_>) {
    hand.files_written();
    let root = hand.root.clone();
    let owners = hand.owners_settings();
    hand.ipad.app(|this, _, _| {
        assert_eq!(this.setup.hosts, [OWNERS], "only the owner's host");
        assert!(
            practice::name(&this.terminal.reconnect.target).is_none(),
            "a practice host is on the screen"
        );
        assert!(
            this.board
                .hidden
                .keys()
                .all(|host| practice::name(host).is_none())
        );
        let values = this.settings_values();
        let found = crate::settings::load_copy(&root.join("state"));
        let found = found.unwrap_or_else(|error| panic!("settings: {error}"));
        assert_eq!(values, owners, "the owner changed nothing");
        assert_eq!(values, found, "and so the file says");
    });
    assert!(!session_of(hand).join(OWNER).exists(), "a copy is left");
}

fn session_of(hand: &Hand<'_>) -> std::path::PathBuf {
    let all = std::fs::read_dir(hand.root.join("sessions"));
    let all = all.into_iter().flatten();
    let mut all: Vec<_> = all.filter_map(|entry| Some(entry.ok()?.path())).collect();
    assert_eq!(all.len(), 1, "one record");
    all.remove(0)
}

/// What a page offers to do again because it has no result, or a bad one.
fn offered(hand: &mut Hand<'_>) -> Vec<String> {
    let Some(Card::Summary(summary)) = card(&mut hand.ipad) else {
        return Vec::new();
    };
    let failures = summary.failures;
    let again = failures.all.iter().chain(&failures.open);
    let again = again.filter(|one| one.waits_for.is_none());
    again.map(|one| one.gesture.clone()).collect()
}

/// What the hand does in a gesture.
type Plays = fn(&mut Hand<'_>, &Gesture);

/// The gestures of `catalog` with breaks at the places that `seed` chooses, each within
/// so many moves of the hand.
pub(super) fn hour(
    seed: u64,
    within: usize,
    catalog: Catalog,
    plays: Plays,
    cx: &mut TestAppContext,
) {
    let mut dice = Dice(seed);
    let player = Player {
        // Every other owner has changed all settings.
        own_ways: dice.below(2) == 0,
        ..Player::default()
    };
    let mut hand = Hand::begin(catalog, player, cx);
    let mut story: Vec<String> = Vec::new();
    let mut breaks = 30;
    // Gestures in which the app ended by itself.
    let mut blamed = BTreeSet::new();
    loop {
        if breaks > 0 && dice.below(2) == 0 {
            breaks -= 1;
            if let Some(how) = breaks_off_early(&mut hand, &mut dice) {
                eprintln!("{how}");
                story.push(how);
            }
        }
        let Some(gesture) = hand.turn() else {
            hand.page_ready();
            gives_back(&mut hand);
            // What nobody can settle in a host test fails each time.
            let next = offered(&mut hand)
                .into_iter()
                .find(|id| id != "start.build");
            let Some(next) = next else { break };
            story.push(format!("back to {next}"));
            // A gesture that nothing settles any more would be offered for ever.
            let told = || format!("seed {seed}: {story:#?}");
            assert!(story.len() < 200, "{}", told());
            let press = Press::Redo(next);
            hand.ipad
                .app(|this, _, cx| this.press_device_check(None, press, cx));
            continue;
        };
        // After a composition that was broken off the status line asks for a tap. On
        // an iPad a key is enough, because UIKit gives its text client up.
        let paused = hand
            .ipad
            .app(|this, _, _| this.terminal.input.requires_gesture());
        if paused {
            hand.ipad.tap_terminal();
        }
        if breaks > 0 && dice.below(3) > 0 {
            breaks -= 1;
            hand.ipad.stops_in = Some(dice.below(within));
        }
        let played = catch_unwind(AssertUnwindSafe(|| {
            plays(&mut hand, &gesture);
            hand.close(&gesture);
        }));
        hand.ipad.stops_in = None;
        if let Err(why) = played {
            if !why.is::<Stopped>() {
                // Where it stood, for the one who reads the failure.
                let paused = hand.ipad.app(|this, _, _| {
                    let input = &this.terminal.input;
                    (input.requires_gesture(), input.held_until_tap())
                });
                let record = hand.ipad.record();
                let told = record.iter().filter(|event| {
                    let line = serde_json::to_string(event).unwrap_or_default();
                    !["screen", "drawn", "frame", "candidate"]
                        .iter()
                        .any(|kind| line.contains(&format!("\"k\":\"{kind}\"")))
                });
                let told: Vec<String> = told.map(|event| format!("{event:?}")).collect();
                eprintln!(
                    "seed {seed}: {story:#?}\n{}\n{}\npaused: {paused:?}",
                    told.join("\n"),
                    hand.ipad.rows().join("\n"),
                );
                resume_unwind(why);
            }
            let how = BREAKS[dice.below(BREAKS.len())];
            eprintln!("{}: {how:?}", gesture.id);
            story.push(format!("{}: {how:?}", gesture.id));
            if matches!(how, Break::Crash) {
                blamed.insert(gesture.id.clone());
            }
            breaks_off(&mut hand, how);
        }
    }
    hand.files_written();
    let dir = session_of(&hand);
    let results = hand.results();
    let told = || format!("seed {seed}: {story:#?}\n{}", results.log());
    // One line for each event, and no number twice or left out.
    let log = std::fs::read_to_string(dir.join(EVENTS)).unwrap_or_default();
    if let Err(error) = parse_record(&log) {
        panic!("{error}\n{}", told());
    }
    assert!(dir.join(RESULTS).is_file() && !dir.join(STATE).exists());
    // Each attempt of a claim once.
    let mut seen = BTreeSet::new();
    for claim in &results.claims {
        let key = (&claim.gesture, claim.attempt, &claim.say);
        assert!(seen.insert(key), "twice: {key:?}\n{}", told());
    }
    // To break off is no fault of yebisu's, and so is a hand that says too early
    // that nothing came of what it did.
    let wrong: Vec<_> = results
        .claims
        .iter()
        .filter(|claim| claim.status == Status::Fail && claim.gesture != "start.build")
        .filter(|claim| !blamed.contains(&claim.gesture))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}\n{}", told());
    let here = |claim: &&ClaimResult| claim.gesture != "start.build";
    let claims: Vec<ClaimResult> = results.claims.iter().filter(here).cloned().collect();
    let open: Vec<_> = items(&claims)
        .into_iter()
        .filter(|item| item.status != Status::Pass)
        .collect();
    assert!(open.is_empty(), "{open:#?}\n{}", told());
    eprintln!("seed {seed}: {} breaks", story.len());
}

/// 「操作したのに反応がない」 by an owner who is not through, or taps the wrong button,
/// at several places of every gesture (`YEBISU_HAND_STEP` moves apart). yebisu did
/// what it had to do so far, so nothing may fail.
#[gpui::test]
fn a_hand_that_is_not_through_cannot_blame_the_app(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::a_hand_that_is_not_through_cannot_blame_the_app"
    )) {
        return;
    }
    let step = std::env::var("YEBISU_HAND_STEP").ok();
    let step = step.and_then(|step| step.parse().ok()).unwrap_or(47);
    let catalog = hands().select(|gesture| gesture.id != "start.build");
    let mut hand = Hand::begin(catalog, Player::default(), cx);
    let mut wrong = Vec::new();
    while let Some(gesture) = hand.turn() {
        for moves in (1..).step_by(step) {
            if hand
                .ipad
                .app(|this, _, _| this.terminal.input.requires_gesture())
            {
                hand.ipad.tap_terminal();
            }
            hand.ipad.stops_in = Some(moves);
            let played = catch_unwind(AssertUnwindSafe(|| act(&mut hand, &gesture)));
            hand.ipad.stops_in = None;
            match played {
                Ok(()) => break,
                Err(why) if !why.is::<Stopped>() => resume_unwind(why),
                Err(_) => {}
            }
            hand.ipad.let_go();
            hand.reads_card();
            if hand.offers("device-check-nothing") {
                hand.finger_on("device-check-nothing");
                if let Some(Card::Step(step)) = card(&mut hand.ipad)
                    && step.turn == Turn::Failed
                {
                    wrong.push(format!("{} after {moves}: {:?}", gesture.id, step.claims));
                }
            }
            if hand.ipad.composing.is_some() {
                hand.ipad.cancel();
            }
            again(&mut hand);
            hand.ipad.settles(
                "the next attempt",
                |ipad| matches!(card(ipad), Some(Card::Step(step)) if step.turn != Turn::Preparing),
            );
        }
        hand.close(&gesture);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The one that the caller names, or the test's own.
pub(super) fn seed(own: u64) -> u64 {
    let seed = std::env::var("YEBISU_HAND_SEED").ok();
    seed.and_then(|seed| seed.parse().ok()).unwrap_or(own)
}

macro_rules! hours {
    ($($test:ident: $seed:literal,)*) => {
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                if alone(concat!(module_path!(), "::", stringify!($test))) {
                    hour(seed($seed), 120, hands(), act, cx);
                }
            }
        )*
    };
}

hours! {
    an_hour_with_breaks_ends_like_one_without: 3,
    an_hour_with_skips_and_crashes_ends_like_one_without: 2,
}

//! A scripted hand plays the shipped catalog on the real app.
//!
//! The view, the recorder, the runner with its card, the practice hosts and the
//! judge are those of a build with the session. Only the iPad is made: the hand
//! presses keys, composes, touches and turns through the calls herdr-uikit
//! makes, looks at what was drawn and answers the card with a finger. So these
//! tests show that an owner who does what the card says can settle every claim,
//! and that a fault fails the claim that names it. They show nothing of UIKit,
//! of an input method or of a glyph, and their results say `host_test`.
//!
//! | File | What it stands for |
//! |---|---|
//! | `ipad` | the screen, its glass, time, and the moments where a fault comes in |
//! | `keyboard` | the hardware keyboard and the Japanese input method |
//! | `eyes` | what the hand sees |
//! | `session` | the card, and the results the session writes |
//! | `keys`, `ime` | the plays, one function a gesture |
//! | `faults` | what goes wrong on purpose, one row a fault |
//! | `interrupted` | an hour in which the owner keeps breaking off |
//! | `alone` | a process for each test |
//!
//! # A new gesture
//!
//! 1. Write its play: a function that does what the card's steps say with
//!    `hand.ipad` and answers each question with `hand.answer(question, choice)`
//!    from what [`eyes`] sees, never from what it did.
//! 2. Add a line to `plays!`. Every claim must pass there.
//! 3. Add rows to `faults!`, until every claim has one that fails it
//!    (`every_gesture_is_played_and_every_claim_can_fail`).
//!
//! Wait for what the hand would wait for with `ipad.until`, for a cue of the
//! gesture with `ipad.cue`, and rest with `ipad.wait`; the last two cost no real
//! time. A failed test prints the session's log;
//! `cargo test -p yebisu hand_tests::keys_cat` runs one gesture.
use gpui::TestAppContext;
use std::{collections::BTreeSet, process::Command};
use yebisu_check::{
    catalog::{Catalog, Gesture},
    checks::Check,
    result::{ClaimResult, Environment, Status},
};

mod alone;
mod eyes;
mod faults;
mod ime;
mod interrupted;
mod ipad;
mod keyboard;
mod keys;
mod session;
use alone::alone;
use ipad::{Bends, Moment};
use keyboard::Confirms;
use session::{Hand, Player, Results};

/// Plays one gesture.
type Play = fn(&mut Hand<'_>);

/// A test for each gesture, and the list of all plays.
macro_rules! plays {
    ($($test:ident: $id:literal => $play:expr,)*) => {
        const PLAYS: &[(&str, Play)] = &[$(($id, $play),)*];
        $(
            #[gpui::test]
            fn $test(cx: &mut TestAppContext) {
                if alone(concat!(module_path!(), "::", stringify!($test))) {
                    holds(&play(&[$id], Player::default(), cx), &[], &[]);
                }
            }
        )*
    };
}

plays! {
    start_build: "start.build" => |_| {},
    keys_printf: "keys.printf" => keys::printf,
    keys_text: "keys.text" => keys::text,
    keys_emoji: "keys.emoji" => keys::emoji,
    keys_arrow_held: "keys.arrow_held" => keys::arrow_held,
    keys_ctrl_held: "keys.ctrl_held" => keys::ctrl_held,
    keys_cat: "keys.cat" => keys::cat,
    keys_escape: "keys.escape" => keys::escape,
    ime_sentence: "ime.sentence" => ime::sentence,
    ime_rotate: "ime.rotate" => ime::rotate,
    ime_emoji_clause: "ime.emoji_clause" => ime::emoji_clause,
    ime_escape: "ime.escape" => ime::escape,
    ime_pane_switch: "ime.pane_switch" => ime::pane_switch,
    ime_right_edge: "ime.right_edge" => ime::right_edge,
}

/// Items whose claim fails although nobody made a mistake.
///
/// The model, the system and the commit belong to a build on a device; a test
/// must not get them.
const NOT_HERE: &[&str] = &["p15h/seq-1.4", "p15h/seq-1.3", "p15h/seq-1.1"];

fn shipped() -> Catalog {
    Catalog::shipped().unwrap_or_else(|error| panic!("{error}"))
}

fn act(hand: &mut Hand<'_>, gesture: &Gesture) {
    let play = PLAYS.iter().find(|(named, _)| *named == gesture.id);
    play.unwrap_or_else(|| panic!("nobody plays {}", gesture.id))
        .1(hand);
}

/// Plays the gestures `ids` in one session, to the end of it.
#[track_caller]
fn play(ids: &[&str], player: Player, cx: &mut TestAppContext) -> Results {
    let catalog = shipped().select(|gesture| ids.contains(&gesture.id.as_str()));
    let mut hand = Hand::begin(catalog, player, cx);
    while let Some(gesture) = hand.turn() {
        act(&mut hand, &gesture);
        hand.close(&gesture);
    }
    hand.results()
}

/// Every claim passed, except that those about the items `fails` failed and
/// those about `open` stayed unproven.
#[track_caller]
fn holds(results: &Results, fails: &[&str], open: &[&str]) {
    let about = |claim: &ClaimResult, items: &[&str]| {
        let mut named = claim.items.iter().map(String::as_str);
        named.any(|item| items.contains(&item))
    };
    let wrong: Vec<_> = results
        .claims
        .iter()
        .filter(|claim| {
            if about(claim, fails) || about(claim, NOT_HERE) {
                claim.status != Status::Fail
            } else if about(claim, open) {
                matches!(claim.status, Status::Pass | Status::Fail)
            } else {
                claim.status != Status::Pass
            }
        })
        .map(|claim| (&claim.items, &claim.say, claim.status, &claim.why))
        .collect();
    assert!(
        wrong.is_empty() && !results.claims.is_empty(),
        "{wrong:#?}\nof\n{}",
        results.log()
    );
    // Whatever passed here is no evidence about a device (rule 1).
    assert_eq!(results.build.environment, Environment::HostTest);
}

/// The fault of the row `name` fails what it names and nothing else.
#[track_caller]
fn fails(name: &str, cx: &mut TestAppContext) {
    let row = faults::FAULTS.iter().find(|(named, _)| *named == name);
    let (_, fault) = row.unwrap_or_else(|| panic!("no fault {name}"));
    let player = Player {
        bends: fault.bends,
        ..Player::default()
    };
    holds(&play(&[fault.gesture], player, cx), fault.fails, fault.open);
}

fn gestures() -> Vec<Gesture> {
    shipped().gestures
}

#[test]
fn every_gesture_is_played_and_every_claim_can_fail() {
    let played: Vec<&str> = PLAYS.iter().map(|(id, _)| *id).collect();
    let catalog = gestures();
    let ids: Vec<&str> = catalog.iter().map(|gesture| gesture.id.as_str()).collect();
    assert_eq!(played, ids);
    let rows = faults::FAULTS.iter().map(|(_, fault)| fault);
    let failed: BTreeSet<(&str, &str)> = rows
        .flat_map(|row| row.fails.iter().map(|item| (row.gesture, *item)))
        .collect();
    let safe: Vec<_> = catalog
        .iter()
        .flat_map(|gesture| gesture.claims.iter().map(move |claim| (gesture, claim)))
        // What the app finds out alone has its faults in `auto_tests`.
        .filter(|(_, claim)| !matches!(claim.checks[..], [Check::Auto { .. }]))
        .filter(|(gesture, claim)| {
            let mut items = claim.items.iter().map(String::as_str);
            !items.any(|item| failed.contains(&(gesture.id.as_str(), item)))
        })
        .map(|(gesture, claim)| (&gesture.id, &claim.say))
        .collect();
    assert!(safe.is_empty(), "no fault fails {safe:#?}");
}

/// From the start page to the summary, as the owner goes through it. Then the
/// script that takes a session's results in refuses them.
#[gpui::test]
fn the_whole_session_in_one_go(cx: &mut TestAppContext) {
    if !alone(concat!(module_path!(), "::the_whole_session_in_one_go")) {
        return;
    }
    let catalog = gestures();
    let ids: Vec<&str> = catalog.iter().map(|gesture| gesture.id.as_str()).collect();
    let results = play(&ids, Player::default(), cx);
    holds(&results, &[], &[]);
    let claims = catalog.iter().map(|gesture| gesture.claims.len());
    assert_eq!(results.claims.len(), claims.sum::<usize>());
    let ingest = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/device_check/ingest.py"
    );
    let taken = Command::new("python3")
        .arg(ingest)
        .arg(&results.dir)
        .output()
        .unwrap_or_else(|error| panic!("python3: {error}"));
    let said = String::from_utf8_lossy(&taken.stderr);
    assert!(
        !taken.status.success() && said.contains("prove nothing about a device"),
        "{said}"
    );
    // And takes the same ones from an iPad.
    const TAKE: &str = r#"
import json, sys
sys.path.insert(0, sys.argv[1])
import ingest, inventory
results = json.load(open(sys.argv[2], encoding="utf-8"))
results["build"].update(environment="device", model="iPad16,6", commit="a" * 40)
kept = ingest.check(results, inventory.items(inventory.load()), lambda commit: True)
print(ingest.file_name(kept), kept["date"], len(kept["items"]))
"#;
    let taken = Command::new("python3")
        .args(["-B", "-c", TAKE])
        .arg(std::path::Path::new(ingest).with_file_name(""))
        .arg(results.dir.join("results.json"))
        .output()
        .unwrap_or_else(|error| panic!("python3: {error}"));
    assert!(
        taken.status.success(),
        "{}",
        String::from_utf8_lossy(&taken.stderr)
    );
}

/// Plays the whole session and returns what did not pass although it should.
fn whole(player: Player, cx: &mut TestAppContext) {
    let catalog = gestures();
    let ids: Vec<&str> = catalog.iter().map(|gesture| gesture.id.as_str()).collect();
    holds(&play(&ids, player, cx), &[], &[]);
}

/// The owner uses yebisu in another way than it is installed: no option is at
/// its default, the app is zoomed, and the keyboard is a Japanese one.
#[gpui::test]
fn the_owners_own_settings_spoil_no_gesture(cx: &mut TestAppContext) {
    if alone(concat!(
        module_path!(),
        "::the_owners_own_settings_spoil_no_gesture"
    )) {
        let player = Player {
            own_ways: true,
            ..Player::default()
        };
        whole(player, cx);
    }
}

/// On an 11-inch iPad the card takes a larger share of the screen.
#[gpui::test]
fn the_card_hides_nothing_on_a_smaller_ipad(cx: &mut TestAppContext) {
    if alone(concat!(
        module_path!(),
        "::the_card_hides_nothing_on_a_smaller_ipad"
    )) {
        let player = Player {
            screen: Some((834., 1210.)),
            ..Player::default()
        };
        whole(player, cx);
    }
}

/// The card stays as long as it was planned, and nobody touches anything.
#[gpui::test]
fn a_hand_that_does_nothing_leaves_no_pass(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::a_hand_that_does_nothing_leaves_no_pass"
    )) {
        return;
    }
    let mut hand = Hand::begin(shipped(), Player::default(), cx);
    while let Some(gesture) = hand.turn() {
        hand.ipad.idle(u64::from(gesture.seconds) * 1000);
        hand.give_up(&gesture);
    }
    let results = hand.results();
    let passed = results.claims.iter().filter(|c| c.status == Status::Pass);
    assert_eq!(passed.count(), 0, "{}", results.log());
}

/// The same plays without a press behind the keys and a finger on the glass:
/// every claim that asks for a hand's key or touch stays unproven.
#[gpui::test]
fn input_that_no_hand_made_proves_no_hand(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::input_that_no_hand_made_proves_no_hand"
    )) {
        return;
    }
    let player = Player {
        synthetic: true,
        ..Player::default()
    };
    // The picker's emoji has no key, so nothing in the record tells it from a
    // test's: there only the results' environment does.
    let ids: Vec<&str> = PLAYS.iter().map(|(id, _)| *id).collect();
    let results = play(&ids, player, cx);
    let passed: BTreeSet<&str> = results
        .claims
        .iter()
        .filter(|claim| claim.status == Status::Pass)
        .map(|claim| claim.gesture.as_str())
        .collect();
    assert_eq!(passed, BTreeSet::from(["keys.emoji"]), "{}", results.log());
    assert_eq!(results.build.environment, Environment::HostTest);
}

/// iPadOS may also leave the composed text to yebisu when it confirms it.
#[gpui::test]
fn a_sentence_confirmed_by_unmarking_it(cx: &mut TestAppContext) {
    if alone(concat!(
        module_path!(),
        "::a_sentence_confirmed_by_unmarking_it"
    )) {
        let player = Player {
            confirms: Confirms::ByUnmarking,
            ..Player::default()
        };
        holds(&play(&["ime.sentence"], player, cx), &[], &[]);
    }
}

/// The input method confirms the old text although yebisu dropped it, as with a
/// tap on a candidate: yebisu refuses it, and nothing else changes.
#[gpui::test]
fn a_late_confirmation_reaches_no_pane(cx: &mut TestAppContext) {
    const LATE: Bends = &[(Moment::Dropped, |ipad| {
        faults::new_pane(ipad);
        ipad.insert_text("古い記録");
    })];
    if alone(concat!(
        module_path!(),
        "::a_late_confirmation_reaches_no_pane"
    )) {
        let player = Player {
            bends: LATE,
            ..Player::default()
        };
        holds(&play(&["ime.pane_switch"], player, cx), &[], &[]);
    }
}

/// The Return that should have confirmed the old text is a key once yebisu
/// dropped it. It may reach the new pane, and the result says whether it did.
#[gpui::test]
fn the_late_return_is_written_down(cx: &mut TestAppContext) {
    if alone(concat!(module_path!(), "::the_late_return_is_written_down")) {
        let results = play(&["ime.pane_switch"], Player::default(), cx);
        holds(&results, &[], &[]);
        let about = |claim: &&ClaimResult| claim.items.iter().any(|item| item == "dc-p4/7.2");
        let claim = results.claims.iter().find(about);
        let notes: Vec<_> = claim.into_iter().flat_map(|claim| &claim.notes).collect();
        assert_eq!(notes.len(), 1, "{:#?}", results.claims);
        assert_eq!(notes[0].value["times"], 1, "{notes:?}");
    }
}

/// Were a tap needed before a key reaches the new pane, the rest would hold too.
#[gpui::test]
fn a_late_return_that_is_refused_is_written_down_as_none(cx: &mut TestAppContext) {
    const KEPT: Bends = &[(Moment::Dropped, faults::refuse)];
    if alone(concat!(
        module_path!(),
        "::a_late_return_that_is_refused_is_written_down_as_none"
    )) {
        let player = Player {
            bends: KEPT,
            ..Player::default()
        };
        let results = play(&["ime.pane_switch"], player, cx);
        holds(&results, &[], &[]);
        let mut notes = results.claims.iter().flat_map(|claim| &claim.notes);
        assert!(notes.all(|note| note.value == "none"), "{}", results.log());
    }
}

/// The owner looks at another app in the middle of a word.
#[gpui::test]
fn the_home_screen_in_the_middle_of_a_gesture(cx: &mut TestAppContext) {
    const AWAY: Bends = &[(Moment::AfterText(9), |ipad| {
        ipad.leave();
        ipad.wait(3000);
        ipad.come_back();
    })];
    if alone(concat!(
        module_path!(),
        "::the_home_screen_in_the_middle_of_a_gesture"
    )) {
        let player = Player {
            bends: AWAY,
            ..Player::default()
        };
        holds(&play(&["keys.text"], player, cx), &[], &[]);
    }
}

/// The owner chose to reconnect with a tap. After the Home Screen the next
/// gesture still finds its host, without one.
#[gpui::test]
fn the_gesture_after_the_home_screen_finds_its_host(cx: &mut TestAppContext) {
    const AWAY: Bends = &[(Moment::AfterText(1), |ipad| {
        ipad.arrive();
        ipad.leave();
        ipad.wait(3000);
        ipad.come_back();
    })];
    if alone(concat!(
        module_path!(),
        "::the_gesture_after_the_home_screen_finds_its_host"
    )) {
        let player = Player {
            bends: AWAY,
            own_ways: true,
            ..Player::default()
        };
        let ids = ["keys.emoji", "keys.arrow_held", "ime.escape"];
        holds(&play(&ids, player, cx), &[], &[]);
    }
}

/// A letter that comes once more when its gesture is over fails that gesture
/// and not the one on the card.
#[gpui::test]
fn a_late_double_fails_the_gesture_it_came_from(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::a_late_double_fails_the_gesture_it_came_from"
    )) {
        return;
    }
    let catalog = shipped().select(|g| ["keys.text", "keys.emoji"].contains(&g.id.as_str()));
    let mut hand = Hand::begin(catalog, Player::default(), cx);
    let mut first = true;
    while let Some(gesture) = hand.turn() {
        if !std::mem::take(&mut first) {
            faults::send_late(&mut hand.ipad, "fresh");
            let failed = |claim: &ClaimResult| claim.status == Status::Fail;
            hand.ipad.must("the late text", |ipad| {
                ipad.app(|this, _, _| {
                    let run = this.device_check.run();
                    run.is_some_and(|run| run.session.results().iter().any(failed))
                })
            });
        }
        act(&mut hand, &gesture);
        hand.close(&gesture);
    }
    let results = hand.results();
    let of = |id: &str, status: Status| {
        let claims = results.claims.iter();
        claims
            .filter(|c| c.gesture == id && c.status == status)
            .count()
    };
    let found = (
        of("keys.text", Status::Fail),
        of("keys.emoji", Status::Pass),
    );
    assert_eq!(found, (3, 1), "{:#?}\n{}", results.claims, results.log());
}

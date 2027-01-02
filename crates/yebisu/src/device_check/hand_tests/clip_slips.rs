//! The stage `clip` with a hand that slips: it picks twice, trembles, is too quick or takes
//! the wrong way round. yebisu is right each time, so no claim may fail; what the slip
//! leaves open the card asks for again.
use super::{
    Hand, Player, Results, alone, faults, glass::asked_chord, holds, ipad::Ipad, read_by,
    session::card, shipped,
};
use crate::{
    device_check::view_model::{Card, Turn},
    edit_menu::EditAction,
};
use gpui::{Pixels, Point, TestAppContext};
use yebisu_check::result::{ClaimResult, Status};

const WORD: &str = "日本語";
const LINE: &str = "000-abcdefghijk";

/// One gesture, as `play` does it, without what an earlier one leaves for it.
fn done(id: &str, cx: &mut TestAppContext, play: impl FnOnce(&mut Hand<'_>)) -> Results {
    let catalog = shipped().select(|gesture| gesture.id == id);
    let mut hand = Hand::begin(catalog, Player::default(), cx);
    let turn = hand.turn().unwrap_or_else(|| panic!("no turn"));
    play(&mut hand);
    hand.close(&turn);
    let mut results = hand.results();
    if read_by(&turn).next().is_some() {
        results.claims.retain(|claim| !claim.why.contains("kept"));
    }
    results
}

/// A test for each slip, with the items that it leaves open.
macro_rules! slips {
    ($($(#[$about:meta])* $test:ident: $gesture:literal, open $open:expr, $play:expr;)*) => { $(
        $(#[$about])*
        #[gpui::test]
        fn $test(cx: &mut TestAppContext) {
            if alone(concat!(module_path!(), "::", stringify!($test))) {
                holds(&done($gesture, cx, $play), &[], &$open);
            }
        }
    )* };
}

fn taps(ipad: &mut Ipad<'_>, control: &'static str) {
    let at = ipad.cx.debug_bounds(control);
    let at = at.unwrap_or_else(|| panic!("no {control}"));
    ipad.touch(at.center());
    ipad.wait(300);
}

/// Selects `text`, looks at the Edit menu, takes the picture of it and picks Copy.
fn copies_with_a_picture(hand: &mut Hand<'_>) {
    let (from, to) = hand.ipad.text(WORD);
    hand.ipad.hold_and_drag(&[from, to]);
    hand.ipad.wait(1000);
    let looks = hand.ipad.sees_the_edit_menu();
    hand.ipad.takes_a_picture();
    hand.ipad.wait(1000);
    hand.ipad.picks_in_the_menu_bar(EditAction::Copy);
    hand.ipad.wait(1500);
    hand.answer("selected", looks);
}

fn copies(hand: &mut Hand<'_>, text: &str) {
    let (from, to) = hand.ipad.text(text);
    hand.ipad.hold_and_drag(&[from, to]);
    hand.ipad.wait(1000);
    hand.ipad.picks_in_the_menu_bar(EditAction::Copy);
    hand.ipad.wait(1000);
}

/// The rounds of the long press, the first of them with a slip: `slip` gets where the
/// finger is held and a place some cells beside it.
fn slips_once(hand: &mut Hand<'_>, slip: impl FnOnce(&mut Ipad<'_>, [Point<Pixels>; 2])) {
    hand.ipad.has_edit_menus();
    let mut slip = Some(slip);
    hand.cycle(|ipad, _| {
        let (at, _) = ipad.text(LINE);
        let (beside, _) = ipad.text("abc");
        if let Some(slip) = slip.take() {
            slip(ipad, [at, beside]);
        } else {
            holds_and_pastes(ipad, at);
        }
    });
}

fn holds_and_pastes(ipad: &mut Ipad<'_>, at: Point<Pixels>) {
    ipad.hold_and_drag(&[at]);
    ipad.wait(700);
    ipad.picks_in_the_long_press(EditAction::Paste);
}

/// Presses what the card asks for with Command down all the time, as a hand does that
/// presses one letter four times.
fn holds_command(hand: &mut Hand<'_>) {
    hand.ipad.press("cmd");
    while let Some((chord, left)) = next_chord(hand) {
        hand.ipad.chord(&chord.replace("cmd-", ""), 66);
        goes_on(hand, left);
    }
    hand.ipad.lift("cmd");
}

/// Presses what the card asks for and lets go of the letter last, as a quick hand does.
fn lets_go_of_the_letter_last(hand: &mut Hand<'_>) {
    while let Some((chord, left)) = next_chord(hand) {
        let keys: Vec<&str> = chord.split('-').collect();
        for key in &keys {
            hand.ipad.press(key);
        }
        hand.ipad.wait(50);
        for key in &keys {
            hand.ipad.lift(key);
            hand.ipad.wait(33);
        }
        goes_on(hand, left);
    }
}

/// The chord that the card asks for, once the app is ready for it, and how many are left.
fn next_chord(hand: &mut Hand<'_>) -> Option<(String, usize)> {
    let ready = |ipad: &mut Ipad<'_>| asked_chord(ipad).is_none_or(|(_, ready, _)| ready);
    hand.ipad.rests_until(ready);
    asked_chord(&mut hand.ipad).map(|(chord, _, left)| (chord, left))
}

fn goes_on(hand: &mut Hand<'_>, left: usize) {
    let lower = |ipad: &mut Ipad<'_>| asked_chord(ipad).is_none_or(|(_, _, now)| now < left);
    hand.ipad.rests_until(lower);
}

fn copies_the_screen(hand: &mut Hand<'_>) {
    hand.ipad.takes_a_picture();
    hand.ipad.copies_the_picture();
    hand.ipad.wait(1000);
}

/// Waits until no image is on its way any more.
fn arrives(hand: &mut Hand<'_>) {
    let busy = |ipad: &mut Ipad<'_>| {
        ipad.app(|this, _, _| this.handoff.preparing || this.handoff.workers > 0)
    };
    hand.ipad.until(|ipad| !busy(ipad));
    hand.ipad.wait(300);
}

/// Opens the settings and the question about the key, and types `letters` in each.
fn asks_about_the_key(hand: &mut Hand<'_>, letters: usize) {
    hand.ipad.chord("cmd-,", 66);
    hand.ipad.until(|ipad| ipad.part("settings").is_some());
    hand.ipad.until(Ipad::shows_its_key);
    for _ in 0..letters {
        hand.ipad.tap_key("a");
    }
    hand.ipad.finger_on_part("settings.key_replace");
    hand.ipad
        .until(|ipad| ipad.part("settings.key_confirm").is_some());
    for _ in 0..letters {
        hand.ipad.tap_key("a");
    }
}

fn taps_keys(hand: &mut Hand<'_>, keys: &[&str]) {
    for key in keys {
        hand.ipad.tap_key(key);
    }
}

slips! {
    paste_is_picked_twice: "clip.edit_menu", open [], |hand| {
        let looks = hand.ipad.sees_the_edit_menu();
        for _ in 0..2 {
            hand.ipad.picks_in_the_menu_bar(EditAction::Paste);
            hand.ipad.wait(1500);
        }
        hand.answer("bare", looks);
    };
    paste_is_picked_twice_with_both_settings: "clip.edit_menu_both", open [], |hand| {
        for _ in 0..2 {
            hand.ipad.picks_in_the_menu_bar(EditAction::Paste);
            hand.ipad.wait(400);
        }
    };
    a_drag_that_stops_short_is_copied_first: "clip.edit_copy", open [], |hand| {
        copies(hand, "日本");
        copies_with_a_picture(hand);
    };
    the_picture_is_forgotten_at_first: "clip.edit_copy", open [], |hand| {
        copies(hand, WORD);
        copies_with_a_picture(hand);
    };
    copy_of_the_edit_bar_comes_first: "clip.edit_copy", open [], |hand| {
        let (from, to) = hand.ipad.text(WORD);
        hand.ipad.hold_and_drag(&[from, to]);
        hand.ipad.wait(1000);
        taps(&mut hand.ipad, "edit-bar-copy");
        copies_with_a_picture(hand);
    };
    /// The finger left its cell, so a range and its edit bar came, which has a Paste too.
    a_finger_trembles_and_takes_the_other_paste: "clip.hold_paste", open [], |hand| {
        slips_once(hand, |ipad, [at, beside]| {
            ipad.hold_and_drag(&[at, beside]);
            ipad.wait(600);
            taps(ipad, "edit-bar-paste");
            // The number on the card stays as it is.
            ipad.wait(1200);
            holds_and_pastes(ipad, at);
        });
    };
    a_finger_trembles_and_begins_again: "clip.hold_paste", open [], |hand| {
        slips_once(hand, |ipad, [at, beside]| {
            ipad.hold_and_drag(&[at, beside]);
            ipad.wait(600);
            taps(ipad, "edit-bar-cancel");
            ipad.wait(5500);
            holds_and_pastes(ipad, at);
        });
    };
    the_menu_is_closed_by_a_tap_beside_it: "clip.hold_paste", open [], |hand| {
        slips_once(hand, |ipad, [at, _]| {
            ipad.hold_and_drag(&[at]);
            ipad.wait(700);
            ipad.tap_terminal();
            ipad.wait(5000);
            holds_and_pastes(ipad, at);
        });
    };
    /// It does not wait for the number, and is one round ahead until the end.
    a_hand_is_ahead_of_the_card: "clip.hold_paste", open [], |hand| {
        slips_once(hand, |ipad, [at, _]| {
            for _ in 0..2 {
                ipad.hold_and_drag(&[at]);
                ipad.picks_in_the_long_press(EditAction::Paste);
            }
        });
    };
    command_stays_down: "clip.plain", open [], holds_command;
    command_stays_down_with_option: "clip.extra_option", open [], holds_command;
    command_stays_down_with_control: "clip.extra_control", open [], holds_command;
    the_letter_goes_up_last: "clip.plain", open [], lets_go_of_the_letter_last;
    the_letter_goes_up_last_with_option: "clip.extra_option", open [], lets_go_of_the_letter_last;
    /// A key that was pressed twice comes again at the end, and the question only then.
    the_question_about_fn_waits_for_the_last_key: "clip.fn", open [], |hand| {
        let mut twice = true;
        while let Some((chord, left)) = next_chord(hand) {
            assert!(!hand.is_asked("held"), "asked while {left} are left");
            hand.ipad.chord(&chord, 66);
            if std::mem::take(&mut twice) {
                hand.ipad.chord(&chord, 66);
            }
            goes_on(hand, left);
        }
        hand.ipad.wait(800);
        hand.answer("held", "with");
    };
    /// Only ⌘V was settled then, and ⇧⌘V is still on the card.
    the_second_chord_comes_before_the_path: "clip.screenshot", open ["dc-p11-154/154-1.5"], |hand| {
        copies_the_screen(hand);
        hand.ipad.chord("cmd-v", 66);
        hand.ipad.chord("cmd-shift-v", 66);
        arrives(hand);
    };
    command_v_twice: "clip.screenshot", open [], |hand| {
        copies_the_screen(hand);
        for chord in ["cmd-v", "cmd-v", "cmd-shift-v"] {
            hand.ipad.chord(chord, 66);
            arrives(hand);
        }
    };
    the_chords_in_the_other_order: "clip.screenshot",
        open ["dc-p11-154/154-1.4", "dc-p11-154/154-1.5", "dc-p11-154/154-1.9"], |hand| {
        copies_the_screen(hand);
        for chord in ["cmd-shift-v", "cmd-v"] {
            hand.ipad.chord(chord, 66);
            arrives(hand);
        }
    };
    a_letter_and_a_key_too_many_in_the_settings: "clip.settings", open [], |hand| {
        asks_about_the_key(hand, 4);
        taps_keys(hand, &["escape", "escape", "e", "e"]);
    };
    /// The input method has the letter then, and no host gets it before Return.
    the_input_is_japanese: "clip.settings", open ["dc-p11-154/P11-1.22"], |hand| {
        hand.ipad.keyboard.japanese = true;
        asks_about_the_key(hand, 3);
        taps_keys(hand, &["escape", "escape"]);
        hand.ipad.type_kana("え");
        hand.ipad.cancel();
    };
    /// The third one is the terminal's.
    escape_three_times: "clip.settings", open [], |hand| {
        asks_about_the_key(hand, 3);
        taps_keys(hand, &["escape", "escape", "escape", "e"]);
    };
}

/// 「操作したのに反応がない」 from an owner who did not give the picture its time.
#[gpui::test]
fn a_picture_that_is_on_its_way_is_not_missing(cx: &mut TestAppContext) {
    if alone(concat!(
        module_path!(),
        "::a_picture_that_is_on_its_way_is_not_missing"
    )) {
        let results = done("clip.screenshot", cx, |hand| {
            copies_the_screen(hand);
            hand.ipad.press("cmd");
            hand.ipad.press("v");
            hand.ipad.let_go();
            hand.finger_on("device-check-nothing");
            hand.ipad.chord("cmd-shift-v", 66);
            arrives(hand);
        });
        holds(&results, &[], &[]);
    }
}

/// The owner begins again while the picture is still on its way: it belongs to the attempt
/// before, and the next one must not find it.
#[gpui::test]
fn a_picture_that_is_on_its_way_spoils_no_new_attempt(cx: &mut TestAppContext) {
    if alone(concat!(
        module_path!(),
        "::a_picture_that_is_on_its_way_spoils_no_new_attempt"
    )) {
        let mut results = done("clip.screenshot", cx, |hand| {
            copies_the_screen(hand);
            hand.ipad.press("cmd");
            hand.ipad.press("v");
            hand.ipad.let_go();
            hand.finger_on("device-check-again");
            hand.turn();
            copies_the_screen(hand);
            for chord in ["cmd-v", "cmd-shift-v"] {
                hand.ipad.chord(chord, 66);
                arrives(hand);
            }
        });
        // Of the first attempt only ⌘V was there, and that came to its end.
        let failed = |claim: &ClaimResult| claim.status == Status::Fail;
        assert!(!results.claims.iter().any(failed), "{}", results.log());
        results.claims.retain(|claim| claim.attempt == 2);
        holds(&results, &[], &[]);
    }
}

/// An owner who sees no letter presses it again. That does not make up for the first one:
/// this is the very defect that the iPad once had.
#[gpui::test]
fn a_second_press_does_not_hide_the_lost_first_letter(cx: &mut TestAppContext) {
    if alone(concat!(
        module_path!(),
        "::a_second_press_does_not_hide_the_lost_first_letter"
    )) {
        let results = done("clip.settings", cx, |hand| {
            asks_about_the_key(hand, 3);
            taps_keys(hand, &["escape", "escape"]);
            faults::refuse(&mut hand.ipad);
            hand.ipad.tap_key("e");
            faults::accept(&mut hand.ipad);
            hand.ipad.wait(700);
            hand.ipad.tap_key("e");
        });
        holds(&results, &["dc-p11-154/P11-1.22"], &[]);
    }
}

/// iPadOS keeps every chord with fn for itself. That is written down for each, and the card
/// lets the owner go on.
#[gpui::test]
fn chords_that_ipados_keeps_are_written_down(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::chords_that_ipados_keeps_are_written_down"
    )) {
        return;
    }
    let results = done("clip.fn", cx, |hand| {
        while next_chord(hand).is_some() {
            hand.ipad.wait(800);
            hand.finger_on("device-check-nothing");
            hand.ipad.wait(300);
        }
        hand.ipad.wait(1500);
        hand.answer("held", "blocked");
        let Some(Card::Step(step)) = card(&mut hand.ipad) else {
            panic!("no card")
        };
        assert!(matches!(step.turn, Turn::Unsettled(_)), "{step:?}");
    });
    for claim in &results.claims {
        let listed = claim.items == ["dc-log-p8/p8mod.34"];
        assert_eq!(claim.status == Status::Pass, listed, "{claim:?}");
        for note in &claim.notes {
            let found = serde_json::json!({"fn ⌘C": [], "fn ⌘V": [], "fn ⇧⌘V": []});
            assert_eq!(note.value, found);
        }
    }
}

/// The settings leave the card no room, and the hand has two things still to do there.
#[gpui::test]
fn the_strip_says_what_comes_next_beside_the_settings(cx: &mut TestAppContext) {
    if !alone(concat!(
        module_path!(),
        "::the_strip_says_what_comes_next_beside_the_settings"
    )) {
        return;
    }
    let player = Player {
        screen: Some((1376., 1032.)),
        ..Player::default()
    };
    let catalog = shipped().select(|gesture| gesture.id == "clip.settings");
    let mut hand = Hand::begin(catalog, player, cx);
    hand.turn();
    hand.ipad.chord("cmd-,", 66);
    hand.ipad.until(|ipad| ipad.part("settings").is_some());
    for (next, touches) in [(0, true), (1, false)] {
        hand.ipad.wait(1000);
        let Some(Card::Step(step)) = card(&mut hand.ipad) else {
            panic!("no card")
        };
        assert_eq!(step.at, Some(next));
        assert!(hand.offers("device-check-next"), "{step:?}");
        if touches {
            hand.ipad.finger_on_part("settings.key_replace");
        }
    }
}

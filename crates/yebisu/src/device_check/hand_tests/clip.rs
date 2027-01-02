//! The stage `clip` of the catalog: Copy and Paste with a keyboard attached.
use super::{ipad::Ipad, session::Hand};
use crate::edit_menu::EditAction;

/// The word that the gestures about the Edit menu print.
const WORD: &str = "日本語";
/// The beginning of the long text that lies on the screen for the chords.
const LINE: &str = "000-abcdefghijk";
/// What a practice host types for an image that it stored.
const PATH: &str = "/practice/paste.png";

plays! {
    clip_edit_menu: "clip.edit_menu" => edit_menu,
    clip_edit_copy: "clip.edit_copy" => edit_copy,
    clip_edit_menu_both: "clip.edit_menu_both" => edit_menu_both,
    clip_hold_paste: "clip.hold_paste" => hold_paste,
    clip_plain: "clip.plain" => chords,
    clip_extra_option: "clip.extra_option" => chords,
    clip_extra_control: "clip.extra_control" => chords,
    clip_fn: "clip.fn" => with_fn,
    clip_screenshot: "clip.screenshot" => screenshot,
    clip_settings: "clip.settings" => settings,
}

/// One gesture after the other, as the chains go. In a narrow window the question about
/// the key lies below the end of the page, so the settings are left out there.
fn in_a_window(screen: (f32, f32), own_ways: bool, cx: &mut gpui::TestAppContext) {
    let narrow = screen.0 < 400.;
    let ids = PLAYS.iter().map(|(id, _)| *id);
    let ids: Vec<&str> = ids.filter(|id| !narrow || *id != "clip.settings").collect();
    let player = super::Player {
        screen: Some(screen),
        own_ways,
        ..super::Player::default()
    };
    super::holds(&super::play(&ids, player, cx), &[], &[]);
}

macro_rules! windows {
    ($($(#[$about:meta])* $test:ident: $screen:expr, own $own:literal;)*) => { $(
        $(#[$about])*
        #[gpui::test]
        fn $test(cx: &mut gpui::TestAppContext) {
            if super::alone(concat!(module_path!(), "::", stringify!($test))) {
                in_a_window($screen, $own, cx);
            }
        }
    )* };
}

windows! {
    the_stage_in_landscape: (1376., 1032.), own false;
    /// There the card has the least room beside the settings.
    the_stage_on_a_smaller_ipad_in_landscape: (1210., 834.), own false;
    /// No option is at its default, and the app is zoomed.
    the_stage_of_an_owner_with_his_own_settings: (1210., 834.), own true;
    the_stage_upright: (1032., 1376.), own false;
    the_stage_in_a_narrow_window: (375., 1032.), own false;
}

/// The owner breaks off at places that a seed chooses, and does everything in the end
/// (`YEBISU_HAND_SEED` plays another way).
#[gpui::test]
fn the_stage_with_breaks(cx: &mut gpui::TestAppContext) {
    if super::alone(concat!(module_path!(), "::the_stage_with_breaks")) {
        let catalog = super::shipped().select(|gesture| gesture.stage == "clip");
        super::interrupted::hour(super::interrupted::seed(1), 40, catalog, super::act, cx);
    }
}

fn shows(text: &'static str) -> impl FnMut(&mut Ipad<'_>) -> bool {
    move |ipad| ipad.count_rows(|row| row.contains(text)) > 0
}

fn edit_menu(hand: &mut Hand<'_>) {
    hand.ipad.wait(1200);
    let looks = hand.ipad.sees_the_edit_menu();
    hand.ipad.wait(1500);
    hand.ipad.picks_in_the_menu_bar(EditAction::Paste);
    hand.ipad.until(shows("menu-hard"));
    hand.ipad.wait(2000);
    hand.answer("bare", looks);
}

fn edit_copy(hand: &mut Hand<'_>) {
    let (from, to) = hand.ipad.text(WORD);
    hand.ipad.hold_and_drag(&[from, to]);
    hand.ipad.wait(1500);
    let looks = hand.ipad.sees_the_edit_menu();
    hand.ipad.takes_a_picture();
    hand.ipad.wait(1000);
    hand.ipad.picks_in_the_menu_bar(EditAction::Copy);
    hand.ipad.wait(1500);
    hand.answer("selected", looks);
}

fn edit_menu_both(hand: &mut Hand<'_>) {
    hand.ipad.wait(1500);
    hand.ipad.picks_in_the_menu_bar(EditAction::Paste);
    hand.ipad.until(shows("menu-both"));
}

/// The hand is slow the second time: it reads the card while the menu stands.
fn hold_paste(hand: &mut Hand<'_>) {
    hand.ipad.has_edit_menus();
    hand.cycle(|ipad, name| {
        let (at, _) = ipad.text(LINE);
        ipad.hold_and_drag(&[at]);
        ipad.wait(if name == "b" { 6000 } else { 700 });
        ipad.picks_in_the_long_press(EditAction::Paste);
    });
}

/// The card names every chord, and the app does the rest.
fn chords(hand: &mut Hand<'_>) {
    hand.cycle(|_, name| panic!("{name} is a chord"));
}

fn with_fn(hand: &mut Hand<'_>) {
    // iPadOS tells no app that fn is held, so the hand's chords look like the plain ones.
    chords(hand);
    hand.ipad.wait(800);
    // Only once every key was pressed.
    if hand.is_asked("held") {
        hand.answer("held", "with");
    }
}

fn screenshot(hand: &mut Hand<'_>) {
    hand.ipad.takes_a_picture();
    hand.ipad.copies_the_picture();
    for (times, chord) in [(1, "cmd-v"), (2, "cmd-shift-v")] {
        hand.ipad.wait(1000);
        hand.ipad.chord(chord, 66);
        hand.ipad.until(|ipad| {
            let typed: String = ipad.rows().concat();
            // The status bar says so while an image is on its way.
            let busy = ipad.app(|this, _, _| this.handoff.preparing || this.handoff.workers > 0);
            !busy && typed.matches(PATH).count() >= times
        });
    }
}

fn settings(hand: &mut Hand<'_>) {
    let opened = |ipad: &mut Ipad<'_>| ipad.part("settings").is_some();
    let types = |ipad: &mut Ipad<'_>| {
        for _ in 0..3 {
            ipad.tap_key("a");
        }
    };
    hand.ipad.chord("cmd-,", 66);
    hand.ipad.until(opened);
    hand.ipad.until(Ipad::shows_its_key);
    types(&mut hand.ipad);
    hand.ipad.wait(1500);
    hand.ipad.finger_on_part("settings.key_replace");
    hand.ipad
        .until(|ipad| ipad.part("settings.key_confirm").is_some());
    types(&mut hand.ipad);
    for key in ["escape", "escape", "e"] {
        hand.ipad.tap_key(key);
    }
}

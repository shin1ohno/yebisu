//! A Korean word at the terminal. UIKit reads all of it from the core, and the
//! program has all but its open syllable, so what is drawn at the cursor begins
//! further on than the document does. The selection, the candidate window and a
//! tap have to count from the same place.
use super::support::{Desk, terminal};
use crate::{app::Smoke, observation::Observation};
use gpui::{
    Bounds, Context, EntityInputHandler as _, Pixels, TestAppContext, Window, point, px, size,
};
use std::{ops::Range, sync::mpsc};

/// The open syllable of `word`, and how much of the word comes before it.
const OPEN: &str = "말";
const BEFORE: usize = 2;

/// 우리말, typed: the program has 우리, and 말 is drawn at the cursor.
fn word(cx: &mut TestAppContext) -> Desk<'_> {
    let mut desk = terminal(cx);
    for syllables in [&["ㅇ", "우"][..], &["ㄹ", "리"], &["ㅁ", "마", OPEN]] {
        for (at, syllable) in syllables.iter().enumerate() {
            desk.korean(at > 0, syllable);
        }
    }
    desk.update(|this, window, cx| {
        assert_eq!(this.composed(), OPEN);
        assert_eq!(this.text_length_utf16(window, cx), Some(BEFORE + 1));
    });
    desk
}

fn cursor(this: &Smoke) -> Bounds<Pixels> {
    let view = &this.terminal;
    view.geometry.cursor(view.live.surface.as_deref())
}

/// Where UIKit is told that `range` of its document is.
fn told(
    this: &mut Smoke,
    range: Range<usize>,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) -> Bounds<Pixels> {
    this.bounds_for_range(range.clone(), Bounds::default(), window, cx)
        .unwrap_or_else(|| panic!("no bounds of {range:?}"))
}

/// UIKit selects the syllable before it writes it again (F23), and puts the
/// caret behind it. The frame has the same selection in the one it draws.
#[gpui::test]
fn the_selection_is_drawn_in_the_open_syllable(cx: &mut TestAppContext) {
    let mut desk = word(cx);
    let (records, recorded) = mpsc::sync_channel(4096);
    desk.update(|this, _, _| this.observation = Observation::injected(records));
    for (selected, drawn) in [
        (BEFORE..BEFORE + 1, 0..1),
        (BEFORE..BEFORE, 0..0),
        (BEFORE + 1..BEFORE + 1, 1..1),
    ] {
        desk.update(|this, window, cx| {
            this.set_selected_text_range(selected.clone(), window, cx);
            assert_eq!(
                this.composition_shown(),
                (OPEN.to_owned(), drawn.clone()),
                "{selected:?}"
            );
        });
        desk.frames();
        let frame = recorded
            .try_iter()
            .filter(|record| record["kind"] == "terminal")
            .last()
            .unwrap_or_else(|| panic!("no frame"));
        assert_eq!(frame["marked"], OPEN);
        assert_eq!(
            frame["selected"],
            serde_json::json!([drawn.start, drawn.end]),
            "{selected:?}"
        );
    }
}

/// The candidates for a syllable (its Hanja) stand where it is drawn: at the
/// cursor, and not as far to the right as the word is long. UIKit is told how
/// wide it is as well, and its caret is as wide as a cell.
#[gpui::test]
fn candidates_stand_at_the_open_syllable(cx: &mut TestAppContext) {
    let mut desk = word(cx);
    for caret_anchor in [false, true] {
        desk.update(|this, window, cx| {
            this.terminal.input.options.caret_anchor = caret_anchor;
            // A syllable takes two cells of a terminal; the font of this test
            // gives it one.
            let end = told(this, BEFORE + 1..BEFORE + 1, window, cx).left();
            let drawn = end - cursor(this).left();
            this.terminal.geometry.cell_width = f32::from(drawn) / 2.;
            let cursor = cursor(this);
            let caret = |is: Bounds<Pixels>| is.size.width < cursor.size.width * 1.5;

            let before = told(this, BEFORE..BEFORE, window, cx);
            assert_eq!(before.origin, cursor.origin, "the caret before it");
            assert!(caret(before), "{before:?}");
            let behind = told(this, BEFORE + 1..BEFORE + 1, window, cx);
            assert!(behind.left() > cursor.left(), "the caret behind it");
            assert!(behind.top() == cursor.top() && caret(behind), "{behind:?}");
            // What the program has of the word is not drawn by the app.
            for range in [BEFORE..BEFORE + 1, 0..BEFORE + 1] {
                let syllable = told(this, range.clone(), window, cx);
                assert_eq!(syllable.origin, cursor.origin, "{range:?}");
                assert_eq!(caret(syllable), caret_anchor, "{range:?}: {syllable:?}");
            }
        });
        desk.frames(); // measures the cells anew
    }
}

/// UIKit asks which character a finger is on and puts its caret there: in
/// front of the syllable or behind it, and never in what the program has.
#[gpui::test]
fn a_tap_in_the_open_syllable_puts_the_caret_there(cx: &mut TestAppContext) {
    let mut desk = word(cx);
    desk.update(|this, window, cx| {
        let cursor = cursor(this);
        let end = told(this, BEFORE + 1..BEFORE + 1, window, cx).left();
        let width = end - cursor.left();
        assert!(width > px(0.), "nothing is drawn");
        for (part, index, drawn) in [(0.1, BEFORE, 0), (0.9, BEFORE + 1, 1)] {
            let finger = point(cursor.left() + width * part, cursor.center().y);
            let at = this.character_index_for_point(finger, window, cx);
            assert_eq!(at, Some(index), "a finger at {part} of the syllable");
            this.set_selected_text_range(index..index, window, cx);
            assert_eq!(this.composition_shown().1, drawn..drawn);
            let caret = told(this, index..index, window, cx);
            let near = Bounds::centered_at(finger, size(width, cursor.size.height));
            assert!(near.contains(&caret.origin), "the caret is at {caret:?}");
        }
    });
}

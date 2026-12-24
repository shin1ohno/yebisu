//! The keys at the end of the status bar, and a touch on their arrow key.
use yebisu_parity::key_rows::{
    Arrow, Entry, Flick, KeyRows, Quick, Reach, Surface, Timer, Zone, arrow_at, catalog,
    quick_keys, quick_width,
};

/// Issue 1168: a choice can be answered without the software keyboard.
#[test]
fn issue_1168_the_keys_show_whenever_a_finger_has_no_other_key() {
    for (software_keyboard, hardware_keyboard, touched, expected) in [
        (false, false, false, true),
        (false, false, true, true),
        (false, true, true, true),
        // Typing on the hardware keyboard: it has the keys itself.
        (false, true, false, false),
        // The key bar and Return are on the software keyboard.
        (true, false, true, false),
        (true, true, true, false),
    ] {
        let reach = Reach {
            software_keyboard,
            hardware_keyboard,
            touched,
        };
        assert_eq!(reach.shows_quick_keys(), expected, "{reach:?}");
    }
}

#[test]
fn enter_stays_longest_as_the_bar_gets_narrower() {
    use Quick::{Arrows, Enter, Escape, Tab};
    for (room, expected) in [
        (400.0, vec![Escape, Tab, Arrows, Enter]),
        (224.0, vec![Escape, Tab, Arrows, Enter]),
        (223.0, vec![Escape, Arrows, Enter]),
        (175.0, vec![Arrows, Enter]),
        (127.0, vec![Enter]),
        (51.0, vec![]),
        (0.0, vec![]),
        (-10.0, vec![]),
        (f32::NAN, vec![]),
    ] {
        let keys = quick_keys(room, &[]);
        assert_eq!(keys, expected, "{room}");
        assert!(keys.is_empty() || quick_width(&keys) <= room);
    }
}

/// The compact row has Escape and Tab; a person can take them off it.
#[test]
fn a_key_of_the_row_below_is_not_drawn_twice() {
    use Quick::{Arrows, Enter, Escape};
    let row = KeyRows::default().entries(Surface::Compact, Zone::Keys);
    assert_eq!(quick_keys(400.0, &row), [Arrows, Enter]);
    let without_escape: Vec<Entry> = row
        .into_iter()
        .filter(|e| *e != Entry::Builtin(2))
        .collect();
    assert_eq!(quick_keys(400.0, &without_escape), [Escape, Arrows, Enter]);
}

#[test]
fn each_key_is_a_built_in_key() {
    let name = |id| catalog::by_id(id).map(|key| key.name);
    for (key, expected) in [
        (Quick::Escape, Some("esc")),
        (Quick::Tab, Some("tab")),
        (Quick::Enter, Some("enter")),
        (Quick::Arrows, None),
    ] {
        assert_eq!(key.id().and_then(name), expected);
    }
    for (arrow, expected) in [
        (Arrow::Up, "up"),
        (Arrow::Down, "down"),
        (Arrow::Left, "left"),
        (Arrow::Right, "right"),
    ] {
        assert_eq!(name(arrow.id()), Some(expected));
    }
}

const KEY: (f32, f32) = (72.0, 44.0);
const CENTRE: (f32, f32) = (36.0, 22.0);

#[test]
fn the_finger_s_place_names_the_arrow() {
    for (point, expected) in [
        (CENTRE, None),
        ((23.0, 22.0), None),
        ((21.0, 22.0), Some(Arrow::Left)),
        ((51.0, 22.0), Some(Arrow::Right)),
        ((36.0, 15.0), Some(Arrow::Up)),
        ((36.0, 29.0), Some(Arrow::Down)),
        // Beyond the key.
        ((36.0, -60.0), Some(Arrow::Up)),
        ((400.0, 22.0), Some(Arrow::Right)),
        ((f32::NAN, 22.0), None),
        ((f32::INFINITY, 22.0), None),
    ] {
        assert_eq!(arrow_at(KEY, point), expected, "{point:?}");
    }
    assert_eq!(arrow_at((0.0, 0.0), CENTRE), None);
}

/// Issue 2082: a swipe on the arrow key sends its arrow once, at the lift.
#[test]
fn issue_2082_a_swipe_sends_one_arrow_at_the_lift() {
    let mut flick = Flick::default();
    assert_eq!(flick.touch(KEY, CENTRE), Timer::Keep);
    assert_eq!(flick.touch(KEY, (36.0, -20.0)), Timer::After(500));
    assert_eq!(flick.arrow(), Some(Arrow::Up));
    assert_eq!(flick.touch(KEY, (37.0, -30.0)), Timer::Keep);
    assert_eq!(flick.release(KEY, (37.0, -30.0)), Some(Arrow::Up));
    assert_eq!(flick, Flick::default());
    // Back to the centre before the lift: nothing.
    flick.touch(KEY, (36.0, -20.0));
    assert_eq!(flick.touch(KEY, CENTRE), Timer::Stop);
    assert_eq!(flick.release(KEY, CENTRE), None);
}

/// Issue 2082: a held arrow repeats, and the lift adds none.
#[test]
fn issue_2082_a_held_arrow_repeats_faster_farther_out() {
    let mut flick = Flick::default();
    let near = (36.0, 4.0);
    assert_eq!(flick.touch(KEY, near), Timer::After(500));
    assert_eq!(flick.fire(KEY, near), (Some(Arrow::Up), Timer::After(100)));
    assert_eq!(flick.fire(KEY, near), (Some(Arrow::Up), Timer::After(100)));
    let beyond = (36.0, -10.0);
    assert_eq!(flick.touch(KEY, beyond), Timer::After(70));
    assert_eq!(flick.touch(KEY, beyond), Timer::Keep);
    let far = (36.0, -60.0);
    assert_eq!(flick.fire(KEY, far), (Some(Arrow::Up), Timer::After(40)));
    // Another arrow starts its hold over.
    let left = (4.0, 22.0);
    assert_eq!(flick.touch(KEY, left), Timer::After(500));
    assert_eq!(
        flick.fire(KEY, left),
        (Some(Arrow::Left), Timer::After(100))
    );
    assert_eq!(flick.release(KEY, left), None);
    assert_eq!(flick.fire(KEY, left), (None, Timer::Stop));
}

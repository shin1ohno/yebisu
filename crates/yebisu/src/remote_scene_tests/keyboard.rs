//! A hardware keyboard, the key row under real touches, and the software
//! keyboard.
use super::{
    stage::{NO_MODS, Stage, app, field, no_keys, region, window},
    support::{Outcome, one_ping},
};
use crate::remote_scene::{Around, chrome};
use gpui::{
    EntityInputHandler as _, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, TouchPhase, px,
};
use std::time::Duration;
use yebisu_scene_client::Insets;
use yebisu_scene_wire::{ClientControl, Kinds, Mods, Notes};

fn key(name: &str, types: Option<&str>, modifiers: Modifiers) -> Keystroke {
    Keystroke {
        key: name.to_owned(),
        key_char: types.map(str::to_owned),
        modifiers,
    }
}

fn down(stage: &mut Stage, keystroke: &Keystroke, is_held: bool) {
    stage.cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held,
        prefer_character_input: false,
    });
}

fn up(stage: &mut Stage, keystroke: &Keystroke) {
    stage.cx.simulate_event(KeyUpEvent {
        keystroke: keystroke.clone(),
    });
}

fn key_down(key: &str, text: Option<&str>, repeat: bool, mods: Mods) -> ClientControl {
    ClientControl::KeyDown {
        win: 1,
        key: key.to_owned(),
        text: text.map(str::to_owned),
        repeat,
        mods,
    }
}

fn key_up(key: &str, mods: Mods) -> ClientControl {
    ClientControl::KeyUp {
        win: 1,
        key: key.to_owned(),
        mods,
    }
}

const SHIFT: Mods = Mods {
    shift: true,
    ..NO_MODS
};

fn hears(stage: &mut Stage, wanted: &[ClientControl]) -> Outcome {
    for wanted in wanted {
        assert_eq!(stage.said()?, *wanted);
    }
    stage.silence()
}

fn modifiers(mods: Mods) -> ClientControl {
    ClientControl::Modifiers { win: 1, mods }
}

#[test]
fn a_hardware_key_goes_down_repeats_and_goes_up() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let left = key("left", None, no_keys());
    down(&mut stage, &left, false);
    down(&mut stage, &left, true);
    up(&mut stage, &left);
    // One whose press went elsewhere.
    up(&mut stage, &key("tab", None, no_keys()));
    let wanted = [
        key_down("left", None, false, NO_MODS),
        key_down("left", None, true, NO_MODS),
        key_up("left", NO_MODS),
    ];
    hears(&mut stage, &wanted)?;
    // What it types goes along, except in a shortcut.
    let q = key("q", Some("q"), no_keys());
    down(&mut stage, &q, false);
    up(&mut stage, &q);
    assert_eq!(stage.said()?, key_down("q", Some("q"), false, NO_MODS));
    stage.said()?;
    let ctrl = Modifiers {
        control: true,
        ..no_keys()
    };
    let mods = Mods {
        ctrl: true,
        ..NO_MODS
    };
    stage.cx.simulate_modifiers_change(ctrl);
    down(&mut stage, &key("c", Some("c"), ctrl), false);
    let wanted = [modifiers(mods), key_down("c", None, false, mods)];
    hears(&mut stage, &wanted)
}

#[test]
fn shift_of_the_row_makes_a_capital_of_a_hardware_key() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    stage.act(|this, _, cx| this.row_modifier(yebisu_scene_client::Modifier::Shift, cx));
    let a = key("a", Some("a"), no_keys());
    down(&mut stage, &a, false);
    up(&mut stage, &a);
    let wanted = [
        modifiers(SHIFT),
        key_down("a", Some("A"), false, SHIFT),
        key_up("a", SHIFT),
        modifiers(NO_MODS),
    ];
    hears(&mut stage, &wanted)
}

#[test]
fn command_v_takes_the_clipboard_of_the_ipad_along() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let text = "from the iPad\n二行目";
    stage
        .cx
        .write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
    let command = Modifiers {
        platform: true,
        ..no_keys()
    };
    down(&mut stage, &key("v", None, command), false);
    let mods = Mods {
        cmd: true,
        ..NO_MODS
    };
    let paste = ClientControl::Paste {
        win: 1,
        text: text.to_owned(),
    };
    hears(&mut stage, &[modifiers(mods), paste])
}

/// Where a control of the surface is, in points of the window.
fn middle(stage: &mut Stage, name: &'static str) -> Outcome<gpui::Point<gpui::Pixels>> {
    let bounds = stage.cx.debug_bounds(name).ok_or(name)?;
    assert!(
        bounds.size.width >= px(44.0) && bounds.size.height >= px(44.0),
        "{name}"
    );
    Ok(bounds.center())
}

fn touched<'a>(app: &'a mut gpui::TestAppContext) -> Outcome<Stage<'a>> {
    Stage::with(app, Around::default(), one_ping())
}

#[test]
fn a_key_of_the_row_is_down_as_long_as_the_finger() -> Outcome {
    let mut app = app();
    let mut stage = touched(&mut app)?;
    let right = middle(&mut stage, "remote-key-right")?;
    stage.touch(TouchPhase::Started, right);
    assert_eq!(stage.said()?, key_down("right", None, false, NO_MODS));
    // A mod that moves something hears it again and again.
    stage.wait(Duration::from_millis(410));
    stage.wait(Duration::from_millis(61));
    stage.touch(TouchPhase::Ended, right);
    let wanted = [
        key_down("right", None, true, NO_MODS),
        key_down("right", None, true, NO_MODS),
        key_up("right", NO_MODS),
    ];
    hears(&mut stage, &wanted)?;
    stage.wait(Duration::from_secs(2));
    stage.silence()?;
    // The finger slides off the key.
    let escape = middle(&mut stage, "remote-key-escape")?;
    stage.touch(TouchPhase::Started, escape);
    stage.touch(TouchPhase::Moved, escape + gpui::point(px(0.0), px(-90.0)));
    let wanted = [
        key_down("escape", None, false, NO_MODS),
        key_up("escape", NO_MODS),
    ];
    hears(&mut stage, &wanted)?;
    stage.touch(TouchPhase::Ended, escape);
    stage.silence()
}

#[test]
fn a_modifier_of_the_row_arms_locks_and_lets_go() -> Outcome {
    let mut app = app();
    let mut stage = touched(&mut app)?;
    let shift = middle(&mut stage, "remote-key-shift")?;
    let tap = |stage: &mut Stage, at| {
        stage.touch(TouchPhase::Started, at);
        stage.touch(TouchPhase::Ended, at);
    };
    tap(&mut stage, shift);
    let tab = middle(&mut stage, "remote-key-tab")?;
    tap(&mut stage, tab);
    let wanted = [
        modifiers(SHIFT),
        key_down("tab", None, false, SHIFT),
        key_up("tab", SHIFT),
        modifiers(NO_MODS),
    ];
    hears(&mut stage, &wanted)?;
    // Locked it stays for two keys.
    tap(&mut stage, shift);
    tap(&mut stage, shift);
    tap(&mut stage, tab);
    tap(&mut stage, tab);
    tap(&mut stage, shift);
    let wanted = [
        modifiers(SHIFT),
        key_down("tab", None, false, SHIFT),
        key_up("tab", SHIFT),
        key_down("tab", None, false, SHIFT),
        key_up("tab", SHIFT),
        modifiers(NO_MODS),
    ];
    hears(&mut stage, &wanted)
}

#[test]
fn every_key_of_the_row_is_large_enough_and_on_the_window() -> Outcome {
    for width in [1366.0, 700.0, 400.0, 320.0] {
        let mut app = app();
        let mut stage = touched(&mut app)?;
        stage.cx.simulate_resize(gpui::size(px(width), px(900.0)));
        let row = stage.cx.debug_bounds("remote-keys").ok_or("no row")?;
        for name in [
            "remote-key-escape",
            "remote-key-tab",
            "remote-key-enter",
            "remote-key-left",
            "remote-key-up",
            "remote-key-down",
            "remote-key-right",
            "remote-key-shift",
            "remote-key-ctrl",
            "remote-key-alt",
            "remote-key-cmd",
            "remote-key-paste",
            "remote-key-keyboard",
        ] {
            middle(&mut stage, name)?;
            let bounds = stage.cx.debug_bounds(name).ok_or(name)?;
            assert!(
                bounds.is_contained_within(&row),
                "{name} at {width}: {bounds:?} in {row:?}"
            );
        }
        let place = stage.read(|this| this.fit).ok_or("no place")?.bounds;
        assert!(f32::from(row.top()) >= place.y + place.height - 0.01);
        assert_eq!(f32::from(row.size.height), chrome::row_height(width));
    }
    Ok(())
}

fn takes_text(stage: &mut Stage) -> bool {
    stage.act(|this, window, cx| this.accepts_text_input(window, cx))
}

#[test]
fn the_software_keyboard_follows_the_field_and_the_hand() -> Outcome {
    let mut app = app();
    let mut stage = touched(&mut app)?;
    assert!(!takes_text(&mut stage));
    stage.show(1, 2, field(10, 10))?;
    assert!(takes_text(&mut stage) && stage.read(|this| this.keyboard_wanted));
    stage.show(1, 3, Notes::default())?;
    assert!(!takes_text(&mut stage));

    // By hand, for a mod that listens for keys: characters go as keys.
    let button = middle(&mut stage, "remote-key-keyboard")?;
    stage.touch(TouchPhase::Started, button);
    stage.touch(TouchPhase::Ended, button);
    assert!(takes_text(&mut stage));
    stage.act(|this, window, cx| this.replace_text_in_range(None, "x", window, cx));
    let wanted = [
        key_down("x", Some("x"), false, NO_MODS),
        key_up("x", NO_MODS),
    ];
    hears(&mut stage, &wanted)?;

    // The keyboard's own key puts it away; the button brings it back.
    let up = Around {
        software_keyboard: true,
        keyboard: 300.0,
        ..Around::default()
    };
    stage.act(|this, window, cx| this.set_around(up, window, cx));
    assert!(takes_text(&mut stage));
    // It is away for a moment while it changes to a floating one.
    stage.act(|this, window, cx| this.set_around(Around::default(), window, cx));
    stage.wait(Duration::from_millis(200));
    let floating = Around {
        software_keyboard: true,
        ..Around::default()
    };
    stage.act(|this, window, cx| this.set_around(floating, window, cx));
    stage.wait(Duration::from_secs(1));
    assert!(takes_text(&mut stage));
    stage.act(|this, window, cx| this.set_around(Around::default(), window, cx));
    stage.wait(Duration::from_millis(600));
    assert!(!takes_text(&mut stage));
    // The size changed twice on the way and is the old one again.
    stage.show(1, 4, field(10, 10))?;
    assert!(takes_text(&mut stage), "a field gets it anew");
    Ok(())
}

/// The host does not say again that a field has the keyboard.
#[test]
fn a_tap_on_a_field_brings_the_keyboard_back() -> Outcome {
    let mut app = app();
    let mut stage = touched(&mut app)?;
    let mut notes = field(210, 105);
    notes.regions = vec![
        region(0, 0, 900, 600, Kinds::PRESS),
        region(200, 100, 200, 40, Kinds::PRESS | Kinds::FOCUS),
        region(500, 100, 60, 44, Kinds::CLICK),
    ];
    stage.show(1, 2, notes)?;
    let button = middle(&mut stage, "remote-key-keyboard")?;
    stage.touch(TouchPhase::Started, button);
    stage.touch(TouchPhase::Ended, button);
    assert!(!takes_text(&mut stage), "put away");
    stage.wait(Duration::from_secs(1));
    stage.tap(520.0, 110.0);
    assert!(!takes_text(&mut stage), "a button is no field");
    stage.wait(Duration::from_secs(1));
    stage.tap(300.0, 110.0);
    assert!(takes_text(&mut stage) && stage.read(|this| this.keyboard_wanted));
    Ok(())
}

#[test]
fn a_keyboard_makes_room_for_itself() -> Outcome {
    let mut app = app();
    let mut stage = touched(&mut app)?;
    let row = chrome::row_height(900.0);
    let before = stage.viewport()?;
    assert_eq!(f32::from(before.height), (700.0 - 44.0 - row) * 2.0);
    let around = Around {
        safe_area: Insets {
            bottom: 20.0,
            ..Insets::default()
        },
        keyboard: 300.0,
        software_keyboard: true,
        ..Around::default()
    };
    stage.act(|this, window, cx| {
        this.set_around(around, window, cx);
        cx.notify();
    });
    // The host is asked once it has stopped moving.
    stage.silence()?;
    stage.wait(Duration::from_millis(200));
    let ClientControl::Resize {
        width,
        height,
        scale,
    } = stage.said()?
    else {
        return Err("no resize".into());
    };
    assert_eq!((width, scale), (before.width, before.scale));
    // The keyboard counts from the window's edge, so not the safe area as well.
    assert_eq!(f32::from(height), (700.0 - 44.0 - row - 300.0) * 2.0);
    let keys = stage.cx.debug_bounds("remote-keys").ok_or("no row")?;
    assert_eq!(keys.bottom(), px(400.0), "the row is on the keyboard");
    stage.show(1, 2, Notes::default())?;
    let picture = stage.read(|this| this.fit).ok_or("no place")?;
    assert_eq!(picture.viewport, stage.viewport()?);
    Ok(())
}

#[test]
fn nothing_stays_down_when_the_window_or_the_focus_goes() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let w = key("w", Some("w"), no_keys());
    down(&mut stage, &w, false);
    stage.said()?;
    // A sheet of the app takes the focus.
    stage.cx.update(|window, cx| window.blur(cx));
    stage.cx.run_until_parked();
    assert_eq!(stage.said()?, key_up("w", NO_MODS));
    up(&mut stage, &w);
    stage.silence()?;
    // The host's own popup has the keys next.
    stage.act(|this, window, cx| this.take_keys(window, cx));
    stage.host.say(&window(2, false))?;
    let mut small = stage.viewport()?;
    (small.width, small.height) = (400, 200);
    stage.show_sized(2, 9, Notes::default(), small)?;
    down(&mut stage, &w, false);
    let ClientControl::KeyDown { win, .. } = stage.said()? else {
        return Err("no key".into());
    };
    assert_eq!(win, 2);
    Ok(())
}

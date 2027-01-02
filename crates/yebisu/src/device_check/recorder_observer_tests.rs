//! A Pencil, the key row and the press behind a key, as the observer tells them, and
//! what UIKit changes without a frame of yebisu's.
use super::{
    super::{
        keys,
        native::{self, Sample, pretend},
        pulse,
        rig::{Rig, h1},
    },
    *,
};
use gpui::{TestAppContext, TouchEvent, TouchId, TouchPhase as GpuiPhase, point, px};
use serde_json::{Value, json};
use yebisu_check::event::{Event, Origin};

/// UIKit's touch as herdr-uikit hands it to GPUI.
fn drag(rig: &mut Rig<'_>, phase: GpuiPhase, at: (f32, f32)) {
    rig.cx.simulate_event(TouchEvent {
        id: TouchId(7),
        phase,
        position: point(px(at.0), px(at.1)),
        predicted_position: None,
        force: None,
    });
    rig.cx.run_until_parked();
}

fn contacts(events: &[Event]) -> Vec<(TouchPhase, Pointer)> {
    let contacts = events.iter().filter_map(|event| match event {
        Event::Touch { phase, pointer, .. } => Some((*phase, *pointer)),
        _ => None,
    });
    contacts.collect()
}

/// GPUI reports a Pencil as it reports a finger. The one on the glass was heard just
/// before, and the next finger is a finger again.
#[gpui::test]
fn a_pencil_is_told_from_a_finger(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    keys::pretend::ipad(Some(0));
    for (kind, wanted) in [
        (2, Pointer::Pencil),
        (0, Pointer::Finger),
        (2, Pointer::Pencil),
    ] {
        rig.events();
        let at = (600.0, 500.0);
        touched(On::Window, TouchPhase::Began, pointer(kind), at);
        drag(&mut rig, GpuiPhase::Started, at);
        touched(On::Window, TouchPhase::Ended, pointer(kind), at);
        drag(&mut rig, GpuiPhase::Ended, at);
        assert_eq!(
            contacts(&rig.events()),
            [(TouchPhase::Began, wanted), (TouchPhase::Ended, wanted)]
        );
    }
    keys::pretend::ipad(None);
    assert_eq!(pointer(3), Pointer::Trackpad);
}

/// A finger on UIKit's own key row is no contact of GPUI's. It is recorded with its
/// place, and a finger on the window is not recorded twice.
#[gpui::test]
fn a_finger_on_the_key_row_is_recorded(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    touched(On::Window, TouchPhase::Began, Pointer::Finger, (10.0, 10.0));
    touched(On::Window, TouchPhase::Ended, Pointer::Finger, (10.0, 10.0));
    assert_eq!(contacts(&rig.events()), []);
    touched(
        On::KeyRow,
        TouchPhase::Began,
        Pointer::Finger,
        (700.0, 980.0),
    );
    for _ in 0..3 {
        touched(
            On::KeyRow,
            TouchPhase::Moved,
            Pointer::Finger,
            (720.0, 980.0),
        );
    }
    touched(
        On::KeyRow,
        TouchPhase::Ended,
        Pointer::Finger,
        (730.0, 980.0),
    );
    let events = rig.events();
    // It moves in every frame and is recorded ten times a second.
    assert_eq!(
        contacts(&events),
        [
            (TouchPhase::Began, Pointer::Finger),
            (TouchPhase::Ended, Pointer::Finger),
        ]
    );
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Touch { x, y, cell: None, .. } if (*x, *y) == (730.0, 980.0)
    )));
}

/// A key has the usage and the characters of the press that UIKit gave it, and none of
/// another press, of an old one, or of a key that the app made.
#[gpui::test]
fn a_key_has_the_usage_of_its_own_press(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let press = |phase, usage, characters: &str, plain: &str| {
        pressed(Press {
            phase,
            usage,
            characters: characters.into(),
            plain: plain.into(),
        });
    };
    let keys_of = |events: Vec<Event>| -> Vec<(KeyPhase, Option<u16>, Option<String>)> {
        let keys = events.into_iter().filter_map(|event| match event {
            Event::Key {
                phase,
                usage,
                characters,
                origin,
                ..
            } => {
                assert_eq!(origin, Origin::Hardware);
                Some((phase, usage, characters))
            }
            _ => None,
        });
        keys.collect()
    };
    // Every key is a new press in the ledger, so each has a hand's origin.
    let new_press = || {
        keys::pretend::ipad(Some(0));
        pulse();
        keys::pretend::ipad(Some(1));
    };
    new_press();
    rig.events();
    press(KeyPhase::Down, 0x06, "\u{3}", "c");
    rig.down("ctrl-c", false);
    press(KeyPhase::Up, 0x06, "\u{3}", "c");
    rig.up("ctrl-c");
    // Another letter than the one that the app hears of.
    new_press();
    press(KeyPhase::Down, 0x07, "d", "d");
    rig.down("x", false);
    rig.up("x");
    let (down, up, none) = (KeyPhase::Down, KeyPhase::Up, None::<String>);
    let control = Some("\u{3}".to_owned());
    assert_eq!(
        keys_of(rig.events()),
        [
            (down, Some(6), control.clone()),
            (up, Some(6), control),
            (down, None, none.clone()),
            (up, None, none.clone()),
        ]
    );
    // The same key again, long after its press.
    new_press();
    press(KeyPhase::Down, 0x06, "c", "c");
    with(|state| {
        if let Some((_, at)) = &mut state.observer.press {
            *at = at.checked_sub(SAME).unwrap_or(*at);
        }
    });
    rig.down("c", false);
    assert_eq!(keys_of(rig.events()), [(down, None, none)]);
    keys::pretend::ipad(None);
}

/// herdr-uikit names a shifted key by what it types (`!`), and a key of a kana layout by
/// the US letter on it. Both are the same press of UIKit's.
#[gpui::test]
fn a_key_of_another_layout_has_its_usage_too(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    for (name, usage, characters, plain) in [
        ("!", 0x1e, "!", "1"),
        ("t", 0x17, "か", "か"),
        ("ctrl-t", 0x17, "\u{14}", "か"),
        ("]", 0x32, "]", "]"),
    ] {
        keys::pretend::ipad(Some(0));
        pulse();
        keys::pretend::ipad(Some(1));
        rig.events();
        pressed(Press {
            phase: KeyPhase::Down,
            usage,
            characters: characters.into(),
            plain: plain.into(),
        });
        rig.down(name, false);
        let told = rig.events().into_iter().find_map(|event| match event {
            Event::Key {
                usage, characters, ..
            } => Some((usage, characters)),
            _ => None,
        });
        assert_eq!(
            told,
            Some((Some(usage), Some(characters.to_owned()))),
            "{name}"
        );
        rig.up(name);
    }
    keys::pretend::ipad(None);
}

fn facts(events: &[Event], name: &str) -> Vec<Value> {
    let facts = events.iter().filter_map(|event| match event {
        Event::Screen { key, value } if key == name => Some(value.clone()),
        _ => None,
    });
    facts.collect()
}

/// A menu of UIKit's that flashes under a finger draws no frame of yebisu's, and is
/// seen at the next poll; without a finger the views are looked at ten times a second.
#[gpui::test]
fn uikits_menu_is_seen_under_a_finger_at_every_poll(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let menus = |count| {
        pretend::uikit(Some(Sample {
            edit_menus: Some(count),
            ..Sample::default()
        }));
    };
    menus(0);
    rig.frame();
    drag(&mut rig, GpuiPhase::Started, (600.0, 500.0));
    rig.events();
    for count in [1, 0] {
        menus(count);
        pulse();
    }
    assert_eq!(
        facts(&rig.events(), "mode.native_menus"),
        [json!(1), json!(0)]
    );
    pretend::uikit(None);
}

/// The keys of the row are counted without the views inside them, and the panel's
/// buttons are parts, so that the card keeps clear of them.
#[gpui::test]
fn the_keys_of_the_row_are_counted_and_the_panels_buttons_are_parts(cx: &mut TestAppContext) {
    use super::super::native::NativeKey;
    use yebisu_check::event::Rect;
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let place = Rect {
        x: 700.0,
        y: 300.0,
        w: 60.0,
        h: 44.0,
    };
    let key = |id: &str| NativeKey {
        id: id.into(),
        place,
        ..NativeKey::default()
    };
    let keys = vec![key("key-bar-esc"), key("chevron.up"), key("key-bar-tab")];
    pretend::uikit(Some(Sample {
        key_row: Some((place, keys)),
        buttons: vec![("search.cancel", place)],
        controls: Some(place),
        ..Sample::default()
    }));
    rig.frame();
    let events = rig.events();
    assert_eq!(facts(&events, "mode.key_row"), [json!(2)]);
    for name in ["search.cancel", "window_controls"] {
        assert!(events.iter().any(|event| matches!(
            event,
            Event::Drawn { part, rect: Some(at), .. } if part == name && *at == place
        )));
    }
    pretend::uikit(None);
}

/// The keyboard's own bar and the search panel, as UIKit has them.
#[gpui::test]
fn the_keyboards_bar_and_the_panel_are_told(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    // The field that renames a tab is such a panel too, and no search.
    pretend::uikit(Some(Sample {
        inline: Some(native::NativeField::default()),
        panel: Some((native::style(5), false)),
        ..Sample::default()
    }));
    rig.frame();
    assert_eq!(facts(&rig.events(), "search.style"), Vec::<Value>::new());
    pretend::uikit(Some(Sample {
        assistant: Some((2, 7)),
        search: Some(native::NativeField::default()),
        panel: Some((native::style(1), false)),
        ..Sample::default()
    }));
    rig.frame();
    let events = rig.events();
    assert_eq!(facts(&events, "mode.assistant.groups"), [json!(2)]);
    assert_eq!(facts(&events, "mode.assistant.items"), [json!(7)]);
    assert_eq!(facts(&events, "search.style"), [json!("page_sheet")]);
    // The finger pulls it down, and it goes only if it is let go there.
    pretend::uikit(Some(Sample {
        search: Some(native::NativeField::default()),
        panel: Some((native::style(7), true)),
        ..Sample::default()
    }));
    rig.frame();
    let events = rig.events();
    assert_eq!(facts(&events, "search.going"), [json!(true)]);
    assert_eq!(facts(&events, "search.style"), [json!("popover")]);
    assert_eq!(facts(&events, "mode.assistant.items"), [Value::Null]);
    pretend::uikit(None);
}

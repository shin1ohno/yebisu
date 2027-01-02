//! The rules of the record, and the facts that last.
use super::{
    keys::Press,
    rig::{Rig, h1, judge},
    *,
};
use crate::device_check::tap::Tape;
use gpui::{TestAppContext, px, size};
use yebisu_check::{
    checks::{Check, Pattern, Verdict},
    event::{KeyPhase, LinkState, Origin, Placement, TouchPhase},
};

#[test]
fn only_a_practice_host_and_yebisus_own_fields_may_be_recorded() {
    use super::privacy::may_record;
    let saved = ["me@harbor.example".to_owned(), "harbor".to_owned()];
    let shown = ["test@practice.invalid".to_owned(), "harness".to_owned()];
    let may =
        |field, target: &str, text: &str| may_record(field, target, text, &shown, Some(&saved));
    let (practice, real) = (h1(), "me@harbor.example");
    for field in [Field::Terminal, Field::Find, Field::Rename, Field::Nowhere] {
        assert!(may(field, &practice, "text"), "{field:?}");
        assert!(!may(field, real, "text"), "{field:?}");
        assert!(!may(field, "", "text"), "{field:?} without a host");
    }
    assert!(!may(Field::Terminal, "h1@practice.invalid.example", "x"));
    for field in [Field::Palette, Field::Search, Field::Settings] {
        assert!(may(field, real, "split"), "{field:?}");
        assert!(!may(field, real, "open harbor"), "{field:?} names a host");
        assert!(!may(field, real, "Open HARBOR"), "{field:?} in capitals");
        assert!(!may(field, real, "open harb"), "{field:?} begins a name");
        assert!(may(field, real, "ha"), "{field:?} two letters say nothing");
        assert!(may(field, real, "charb"), "{field:?} inside a word");
        assert!(may(field, real, "harness"), "{field:?} as asked");
        assert!(may(field, real, "harn"), "{field:?} as far as it is typed");
        let unknown = may_record(field, real, "split", &shown, None);
        assert!(!unknown, "{field:?} before the names are known");
    }
    for field in [Field::HostForm, Field::SettingsFile] {
        assert!(may(field, &practice, "にほん"), "{field:?}");
        assert!(may(field, &practice, "test@pra"), "{field:?} as asked");
        assert!(
            !may(field, &practice, "practice"),
            "{field:?} not its start"
        );
        assert!(!may(field, &practice, "me@other"), "{field:?}");
        let home = ["自宅のサーバー".to_owned()];
        for text in ["自宅のサーバー", "わが自宅の"] {
            let named = may_record(field, &practice, text, &[], Some(&home));
            assert!(!named, "{field:?} {text}");
        }
    }
}

#[test]
fn a_saved_host_is_known_by_every_name_it_has() {
    use super::privacy::{names_saved, saved_names};
    let hosts = [
        ("me@harbor.home.example", "Atelier"),
        ("h1@practice.invalid", "h1"),
    ];
    let names = saved_names(hosts.map(|(at, name)| (at, name.to_owned())).into_iter());
    assert_eq!(
        names,
        [
            "me@harbor.home.example",
            "harbor.home.example",
            "harbor",
            "atelier"
        ]
    );
    assert!(names_saved("{\"title\":\"Close Atelier\"}", &names));
    assert!(!names_saved("h1@practice.invalid", &names));
}

/// The table in the module's header.
#[test]
fn only_a_new_press_in_the_ledger_is_a_hardware_key() {
    use super::keys::origin;
    let press = Press {
        fresh: true,
        ..Press::default()
    };
    let keyed = |keyed, before| Press {
        keyed,
        before,
        ..press
    };
    assert_eq!(origin(keyed(1, 0)), Origin::Hardware);
    assert_eq!(origin(keyed(2, 1)), Origin::Hardware, "a second key");
    // The software keyboard's Return: no press, or only one lost long ago.
    assert_eq!(origin(keyed(0, 0)), Origin::Software);
    assert_eq!(origin(keyed(1, 1)), Origin::Software);
    let edit = |press| Press {
        native_edit: true,
        chord: true,
        ..press
    };
    assert_eq!(
        origin(edit(keyed(0, 0))),
        Origin::Menu,
        "picked by a finger"
    );
    assert_eq!(origin(edit(keyed(1, 1))), Origin::Hardware, "Command held");
    let lost = Press {
        fresh: false,
        ..edit(keyed(1, 1))
    };
    assert_eq!(
        origin(lost),
        Origin::Menu,
        "a Command whose release was lost"
    );
    let unseen = Press {
        key_state_only: true,
        ..press
    };
    assert_eq!(origin(unseen), Origin::Menu);
}

#[gpui::test]
fn the_ledger_is_compared_with_what_it_held_before_the_key(cx: &mut TestAppContext) {
    use super::keys::pretend;
    let ledger = |keyed| {
        pretend::set(Some(Press {
            keyed,
            fresh: true,
            ..Press::default()
        }))
    };
    let mut rig = Rig::new(cx, &h1());
    let origins = |rig: &mut Rig| -> Vec<(KeyPhase, Origin)> {
        rig.acts()
            .into_iter()
            .filter_map(|event| match event {
                Event::Key { phase, origin, .. } => Some((phase, origin)),
                _ => None,
            })
            .collect()
    };
    ledger(0);
    rig.down("enter", false);
    rig.up("enter");
    rig.events();
    // A press in the ledger, repeated and released.
    ledger(1);
    rig.down("up", false);
    rig.down("up", true);
    ledger(0);
    rig.up("up");
    // Return of the software keyboard, with a press lost before it.
    ledger(1);
    rig.up("f13");
    rig.down("enter", false);
    rig.up("enter");
    assert_eq!(
        origins(&mut rig),
        [
            (KeyPhase::Down, Origin::Hardware),
            (KeyPhase::Repeat, Origin::Hardware),
            (KeyPhase::Up, Origin::Hardware),
            // A release alone: UIKit kept the press for its input method.
            (KeyPhase::Up, Origin::Hardware),
            (KeyPhase::Down, Origin::Software),
            (KeyPhase::Up, Origin::Software),
        ]
    );
    pretend::set(None);
}

#[gpui::test]
fn a_new_tape_gets_every_fact_once_and_then_only_changes(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = Tape::start();
    rig.frame();
    rig.frame(); // Who takes text is known once a frame was drawn.
    let first = rig.events();
    let count = |events: &[Event], kind: fn(&Event) -> bool| {
        events.iter().filter(|event| kind(event)).count()
    };
    type Fact = (&'static str, fn(&Event) -> bool);
    let facts: [Fact; 5] = [
        (
            "geometry",
            |e| matches!(e, Event::Geometry { columns, rows, .. } if *columns > 20 && *rows > 10),
        ),
        ("focus", |e| {
            matches!(
                e,
                Event::Focus {
                    field: Field::Terminal,
                    ..
                }
            )
        }),
        ("keyboard", |e| matches!(e, Event::Keyboard { .. })),
        (
            "link",
            |e| matches!(e, Event::Link { host, state: LinkState::Connected, .. } if host == "h1"),
        ),
        ("selection", |e| {
            matches!(e, Event::Selection { text: None, .. })
        }),
    ];
    for (name, kind) in facts {
        assert!(count(&first, kind) >= 1, "{name} missing in {first:?}");
    }
    assert!(
        count(&first, |e| matches!(e, Event::Screen { .. })) > 20,
        "{first:?}"
    );
    rig.frame();
    let again = rig.events();
    assert_eq!(again, [], "nothing changed");
    rig.cx.simulate_resize(size(px(700.), px(1000.)));
    rig.frame();
    let turned = rig.events();
    let rotated = |events: &[Event]| {
        judge(
            &Check::Seen {
                what: Pattern::Rotated,
                times: yebisu_check::checks::Times::Exactly(1),
            },
            events,
        )
    };
    let both: Vec<Event> = first.into_iter().chain(turned).collect();
    assert_eq!(rotated(&both), Verdict::Pass, "{both:?}");
    // The new window never comes with the old grid.
    let grids: Vec<_> = both
        .iter()
        .filter_map(|event| match event {
            Event::Geometry {
                width,
                columns,
                terminal,
                ..
            } => Some((*width, *columns, terminal.w)),
            _ => None,
        })
        .collect();
    let columns = |wanted: f32| -> std::collections::BTreeSet<u16> {
        let of = |(width, columns, _): &(f32, u16, f32)| (*width == wanted).then_some(*columns);
        grids.iter().filter_map(of).collect()
    };
    let (wide, narrow) = (columns(1200.), columns(700.));
    assert!(!narrow.is_empty() && wide.is_disjoint(&narrow), "{grids:?}");
}

#[gpui::test]
fn the_keyboard_is_told_from_what_a_hardware_one_leaves(cx: &mut TestAppContext) {
    use crate::shell::key_band::bar::Placement as From;
    let mut rig = Rig::new(cx, &h1());
    let mut seen = |placement, inset: f32, hardware| {
        rig.events();
        rig.ui(|this, _, cx| {
            this.shell.fit.keyboard_placement = placement;
            this.shell.fit.hardware_keyboard_attached = hardware;
            this.shell.fit.insets = Some(gpui::WindowInsets {
                ime: gpui::Edges {
                    bottom: px(inset),
                    ..Default::default()
                },
                ..Default::default()
            });
            cx.notify();
        });
        rig.frame();
        rig.events().into_iter().find_map(|event| match event {
            Event::Keyboard {
                placement,
                frame,
                hardware,
                ..
            } => Some((placement, (frame.y, frame.h), hardware)),
            _ => None,
        })
    };
    assert_eq!(
        seen(From::Docked, 400., false),
        Some((Placement::Docked, (600., 400.), false))
    );
    assert_eq!(seen(From::Docked, 400., false), None, "unchanged");
    assert_eq!(
        seen(From::Floating, 0., false),
        Some((Placement::Floating, (0., 0.), false))
    );
    assert_eq!(
        seen(From::Undocked, 420., false),
        Some((Placement::Split, (580., 420.), false))
    );
    // The bar above the home indicator while a hardware keyboard types.
    assert_eq!(
        seen(From::Docked, 60., true),
        Some((Placement::Hidden, (0., 0.), true))
    );
}

#[gpui::test]
fn a_contact_begins_when_the_finger_lands(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchId, TouchPhase as Phase, point};
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let mut touch = |id, phase, at: f32| {
        rig.cx.simulate_event(TouchEvent {
            id: TouchId(id),
            phase,
            position: point(px(at), px(400.)),
            predicted_position: None,
            force: None,
        });
        rig.cx.run_until_parked();
        rig.acts()
            .into_iter()
            .filter_map(|event| match event {
                Event::Touch { phase, x, .. } => Some((phase, x)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // A tap: GPUI presses and releases at the lift, but the contact is old.
    assert_eq!(touch(1, Phase::Started, 600.), [(TouchPhase::Began, 600.)]);
    assert_eq!(touch(1, Phase::Ended, 601.), [(TouchPhase::Ended, 601.)]);
    // iPadOS takes a contact; GPUI says nothing until the next one.
    assert_eq!(touch(2, Phase::Started, 500.), [(TouchPhase::Began, 500.)]);
    assert_eq!(touch(2, Phase::Cancelled, 500.), []);
    assert_eq!(
        touch(3, Phase::Started, 450.),
        [(TouchPhase::Cancelled, 500.), (TouchPhase::Began, 450.)]
    );
}

#[test]
fn a_test_is_no_finger_and_a_click_is_no_touch() {
    use super::watch::pointer_of;
    use yebisu_check::event::Pointer;
    assert_eq!(pointer_of(true, true), Pointer::Finger);
    assert_eq!(pointer_of(true, false), Pointer::Trackpad);
    assert_eq!(pointer_of(false, true), Pointer::Synthetic);
}

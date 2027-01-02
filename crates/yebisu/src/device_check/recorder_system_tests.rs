//! What UIKit and iPadOS did, and what goes between them and yebisu.
use super::{
    native::{NativeField, Sample, pretend},
    rig::{FIELD, Rig, h1},
    *,
};
use crate::{
    diagnostics,
    edit_menu::{EditAction, MenuPresenter, MenuToken},
    handoff::Payload,
    shell::search::{DismissReason, SearchEvent, tests as search},
};
use gpui::{AnyWindowHandle, EntityInputHandler, Pixels, Point, TestAppContext, point, px};
use serde_json::{Value, json};
use std::{cell::Cell, rc::Rc, time::Duration};
use yebisu_check::event::{Button, By, Found, Opening, Placement, Size, TouchPhase, Via, WITHHELD};

fn fact(events: &[Event], name: &str) -> Option<Value> {
    events.iter().rev().find_map(|event| match event {
        Event::Screen { key, value } if key == name => Some(value.clone()),
        _ => None,
    })
}

/// A text callback of UIKit as herdr-uikit traces it, just before it asks the
/// app.
fn called(client: u64, retired: bool, operation: &'static str) {
    tracing::debug!(
        target: "herdr_uikit::window::text_input::editing",
        client,
        retired,
        operation,
        first_responder = true,
        "native text callback origin"
    );
}

type Called = (String, Option<u64>, bool, Option<Via>, bool);

fn calls(events: Vec<Event>) -> Vec<Called> {
    let calls = events.into_iter().filter_map(|event| match event {
        Event::Mark {
            text,
            client,
            retired,
            accepted,
            ..
        } => Some((text, client, retired, None, accepted)),
        Event::Commit {
            text,
            client,
            retired,
            via,
            accepted,
            ..
        } => Some((text, client, retired, via, accepted)),
        _ => None,
    });
    calls.collect()
}

/// Through the app's own subscriber, as on the iPad.
#[gpui::test]
fn a_callback_names_its_client_and_its_call(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    diagnostics::tests::captured(|codes| {
        called(3, false, "set_marked_text");
        rig.mark("にほん", 0..3);
        called(3, false, "unmark_text");
        rig.commit("日本");
        called(4, false, "insert_text");
        rig.commit("a");
        // Nobody says who this is.
        rig.commit("b");
        let seen = calls(rig.acts());
        assert_eq!(
            seen,
            [
                ("にほん".into(), Some(3), false, None, true),
                ("日本".into(), Some(3), false, Some(Via::Unmark), true),
                ("a".into(), Some(4), false, Some(Via::Insert), true),
                ("b".into(), None, false, None, true),
            ]
        );
        // The SDK fences a replaced client, so the app never hears of it.
        called(3, true, "insert_text");
        called(3, true, "set_marked_text");
        called(3, true, "select_range");
        pulse();
        assert_eq!(
            calls(rig.acts()),
            [
                (WITHHELD.into(), Some(3), true, Some(Via::Insert), false),
                (WITHHELD.into(), Some(3), true, None, false),
            ]
        );
        // One that does reach it is the app's fault, and counted once.
        called(3, true, "insert_text");
        rig.commit("late");
        pulse();
        assert_eq!(
            calls(rig.acts()),
            [("late".into(), Some(3), true, Some(Via::Insert), true)]
        );
        tracing::warn!(target: "herdr_uikit::platform::system", scheme = "https", "not opened");
        assert_eq!(fact(&rig.events(), "open_refused"), Some(true.into()));
        assert_eq!(codes(), Vec::<&str>::new(), "nothing of it is in the log");
    });
}

#[gpui::test]
fn the_keys_owner_and_the_language_are_uikits(cx: &mut TestAppContext) {
    let guide = Rect {
        x: 300.0,
        y: 500.0,
        w: 320.0,
        h: 260.0,
    };
    let sample = |language: &str, class: &str| Sample {
        screen: Some(Size {
            w: 1376.0,
            h: 1032.0,
        }),
        responder: Some(class.into()),
        client: Some(9),
        language: Some(language.into()),
        keyboard: Some(guide),
        edit_menus: Some(2),
        pointer: Some(true),
        ..Sample::default()
    };
    let mut rig = Rig::new(cx, &h1());
    rig.ui(|this, _, _| {
        this.shell.fit.keyboard_placement = crate::shell::key_band::bar::Placement::Floating;
    });
    pretend::uikit(Some(sample("ja-JP", "herdr_uikit::GPUITextInputView1")));
    rig.frame();
    rig.frame();
    let events = rig.events();
    let keyboard = |events: &[Event]| {
        events.iter().rev().find_map(|event| match event {
            Event::Keyboard {
                placement,
                frame,
                language,
                ..
            } => Some((*placement, *frame, language.clone())),
            _ => None,
        })
    };
    let wanted = |language: &str| Some((Placement::Floating, guide, Some(language.to_owned())));
    assert_eq!(keyboard(&events), wanted("ja-JP"));
    let focus = events.iter().rev().find_map(|event| match event {
        Event::Focus {
            responder, client, ..
        } => Some((responder.clone(), *client)),
        _ => None,
    });
    assert_eq!(focus, Some((Some("text".into()), Some(9))));
    let screen = events.iter().rev().find_map(|event| match event {
        Event::Geometry { screen, cell, .. } => Some((*screen, cell.is_some())),
        _ => None,
    });
    assert_eq!(
        screen,
        Some((
            Some(Size {
                w: 1376.0,
                h: 1032.0
            }),
            true
        ))
    );
    assert_eq!(fact(&events, "mode.native_menus"), Some(2.into()));
    let attached = json!({"keyboard": false, "pointer": true});
    assert_eq!(fact(&events, "mode.attached"), Some(attached));
    // The language key draws no frame.
    pretend::uikit(Some(sample("en-US", "HerdrUIKitGPUIView")));
    std::thread::sleep(Duration::from_millis(110));
    pulse();
    pulse();
    assert_eq!(keyboard(&rig.events()), wanted("en-US"));
    pretend::uikit(None);
    assert_eq!(native::named("UISearchBarTextField"), "other");
    assert_eq!(native::named("HerdrNativeSearchField"), "search");
    // The Simulator's QA counts the same views.
    for class in ["_UIEditMenuListView", "_UIEditMenuContainerView", "UIView"] {
        let menu = crate::edit_menu_trace::is_edit_menu_view(class);
        assert_eq!(native::is_edit_menu(class), menu, "{class}");
    }
}

#[gpui::test]
fn the_pasteboard_is_told_apart_from_what_the_session_put_there(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    shows("prompt");
    rig.frame();
    rig.events();
    let reads = |events: Vec<Event>| -> Vec<(String, Option<Found>)> {
        let reads = events.into_iter().filter_map(|event| match event {
            Event::PasteboardRead { by, got } => Some((by, got)),
            _ => None,
        });
        reads.collect()
    };
    let got = |kind: &str, size, own| {
        Some(Found {
            kind: kind.into(),
            size,
            own,
        })
    };
    let paste = |rig: &mut Rig<'_>, text: &str| {
        rig.cx
            .write_to_clipboard(gpui::ClipboardItem::new_string(text.into()));
        rig.ui(|this, _, cx| this.start_paste(false, cx));
        rig.until("the paste", |this| {
            !this.handoff.preparing && this.handoff.workers == 0
        });
        rig.events()
    };
    assert_eq!(
        reads(paste(&mut rig, "foreign")),
        [("paste".into(), got("text", 7, false))]
    );
    assert_eq!(
        reads(paste(&mut rig, "prompt")),
        [("paste".into(), got("text", 6, true))]
    );
    // An image says nothing of itself, so the pasteboard's count tells.
    puts_on_the_pasteboard(|| ());
    let image = Payload::Image(vec![0; 64]);
    pasted(true, Some(&image));
    rig::wrote_pasteboard();
    pasted(true, Some(&image));
    pasted(false, None);
    assert_eq!(
        reads(rig.events()),
        [
            ("paste_image".into(), got("image", 64, true)),
            ("paste_image".into(), got("image", 64, false)),
            ("paste".into(), None),
        ]
    );
    // A copy of another app's, and one of yebisu's.
    let copies = |events: Vec<Event>| -> Vec<(Option<bool>, Vec<String>)> {
        let copies = events.into_iter().filter_map(|event| match event {
            Event::Clipboard { own, types, .. } => Some((own, types)),
            _ => None,
        });
        copies.collect()
    };
    std::thread::sleep(Duration::from_millis(210));
    rig.frame();
    let types = vec!["other".to_owned(), "public.utf8-plain-text".to_owned()];
    assert_eq!(copies(rig.events()), [(Some(false), types.clone())]);
    rig.select_first_word();
    rig.ui(|this, _, cx| this.copy_selection(cx));
    rig.frame();
    assert_eq!(copies(rig.events()), [(Some(true), types)]);
}

/// Between two looks iPadOS copied something, and then the session did: both are in the
/// record, each with its own.
#[gpui::test]
fn a_copy_that_nobody_of_ours_made_is_told_from_the_sessions(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.frame();
    rig.events();
    rig::wrote_pasteboard();
    puts_on_the_pasteboard(|| ());
    let whose = |events: Vec<Event>| -> Vec<(Option<bool>, Option<bool>)> {
        let copies = events.into_iter().filter_map(|event| match event {
            Event::Clipboard { own, put, .. } => Some((own, put)),
            _ => None,
        });
        copies.collect()
    };
    let (no, yes) = (Some(false), Some(true));
    assert_eq!(whose(rig.events()), [(no, no), (no, yes)]);
    rig.select_first_word();
    rig.ui(|this, _, cx| this.copy_selection(cx));
    rig.frame();
    assert_eq!(whose(rig.events()), [(yes, no)]);
}

#[gpui::test]
fn an_address_is_recorded_as_it_was_handed_over(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let handed = |events: Vec<Event>| -> Vec<(Opening, Option<String>, Option<bool>)> {
        let opened = events.into_iter().filter_map(|event| match event {
            Event::Opened {
                to,
                address,
                accepted,
            } => Some((to, address, accepted)),
            _ => None,
        });
        opened.collect()
    };
    let url = "http://127.0.0.1:9/page";
    opened(&h1(), url);
    opened("me@harbor.example", url);
    notified(false);
    assert_eq!(
        handed(rig.events()),
        [
            (Opening::Browser, Some(url.into()), None),
            (Opening::Browser, Some(WITHHELD.into()), None),
            (Opening::Notification, None, Some(false)),
        ]
    );
}

/// UIKit's edit menu: how it ends is the SDK's answer.
struct Presenter {
    next: u64,
    revoked: Rc<Cell<Option<&'static str>>>,
}
impl MenuPresenter for Presenter {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<crate::edit_menu::Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        self.next += 1;
        self.revoked.set(None);
        Some(MenuToken::Recorded(self.next))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        self.revoked.get().map(str::to_owned)
    }
}

#[gpui::test]
fn a_menu_has_a_number_and_an_end(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let revoked = Rc::new(Cell::new(None));
    let presenter = Presenter {
        next: 40,
        revoked: revoked.clone(),
    };
    rig.ui(|this, _, _| this.edit_menu.presenter = Box::new(presenter));
    rig.events();
    let at = point(px(500.), px(400.));
    let open = |rig: &mut Rig<'_>| {
        rig.ui(|this, window, cx| this.present_edit_menu(at, window, cx));
    };
    let menus = |events: Vec<Event>| -> Vec<(Option<u64>, Option<String>, Option<String>)> {
        let menus = events.into_iter().filter_map(|event| match event {
            Event::Menu {
                name,
                id,
                picked,
                ended,
                ..
            } if name == "edit" => Some((id, picked, ended)),
            _ => None,
        });
        menus.collect()
    };
    let some = |text: &str| Some(text.to_owned());
    open(&mut rig);
    open(&mut rig); // replaces the first
    revoked.set(Some("Revoked(ResignedOutside)"));
    rig.ui(|this, window, _| this.edit_menu_check(window));
    open(&mut rig);
    rig.ui(|this, window, cx| {
        let token = Some(MenuToken::Recorded(43));
        this.native_menu_action(EditAction::Paste, token, window, cx);
    });
    revoked.set(Some("Revoked(Closed)"));
    rig.ui(|this, window, _| this.edit_menu_check(window));
    assert_eq!(
        menus(rig.events()),
        [
            (Some(41), None, None),
            (Some(41), None, some("dismissed")),
            (Some(42), None, None),
            (Some(42), None, some("resigned_outside")),
            (Some(43), None, None),
            (Some(43), some("paste"), some("picked")),
        ]
    );
}

#[gpui::test]
fn a_pointer_has_buttons_and_hovers(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let at = point(px(700.), px(500.));
    rig.cx.simulate_mouse_move(at, None, Modifiers::none());
    for button in [MouseButton::Left, MouseButton::Right] {
        rig.cx.simulate_mouse_down(at, button, Modifiers::none());
        rig.cx.simulate_mouse_up(at, button, Modifiers::none());
    }
    let touches: Vec<_> = rig
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Touch { phase, button, .. } => Some((phase, button)),
            _ => None,
        })
        .collect();
    assert_eq!(
        touches,
        [
            (TouchPhase::Hover, None),
            (TouchPhase::Began, Some(Button::Primary)),
            (TouchPhase::Ended, Some(Button::Primary)),
            (TouchPhase::Began, Some(Button::Secondary)),
            (TouchPhase::Ended, Some(Button::Secondary)),
        ]
    );
}

/// GPUI says of every part of a pan that it is where the pan began. The record has to
/// say where the finger was, or no finger would ever have moved anything.
#[gpui::test]
fn a_finger_that_pans_is_where_it_went(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchId};
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let at = |y: f32| point(px(700.), px(y));
    let mut touch = |phase, y| {
        rig.cx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position: at(y),
            // iPadOS says where it expects the finger next.
            predicted_position: Some(at(y - 6.)),
            force: None,
        });
    };
    touch(gpui::TouchPhase::Started, 500.);
    for y in [460., 400., 340.] {
        touch(gpui::TouchPhase::Moved, y);
    }
    touch(gpui::TouchPhase::Ended, 340.);
    let places: Vec<_> = rig
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Touch { phase, x, y, .. } => Some((phase, x, y)),
            _ => None,
        })
        .collect();
    let first = (TouchPhase::Began, 700., 500.);
    assert_eq!(places.first(), Some(&first), "{places:?}");
    // A flick keeps what was expected of it, 6 points.
    let last = places.last().copied();
    assert!(
        matches!(last, Some((TouchPhase::Ended, x, y)) if x == 700. && (y - 340.).abs() <= 6.),
        "{places:?}"
    );
}

#[gpui::test]
fn a_screenshot_says_what_could_be_seen(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.select_first_word();
    rig.frame();
    rig.events();
    system::screenshot();
    let events = rig.events();
    let [Event::Picture { by, parts, .. }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(*by, By::System);
    for part in ["caret", "edit_bar", "status_line"] {
        assert!(parts.iter().any(|name| name == part), "{part}: {parts:?}");
    }
    // The bar lies over the first row, where the selection is.
    for part in ["highlight", "palette"] {
        assert!(!parts.iter().any(|name| name == part), "{part}: {parts:?}");
    }
}

/// The line is in the file before the record says so.
#[gpui::test]
fn a_line_of_the_log_is_recorded_once_it_is_written(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let line = diagnostics::tests::written("grace_held");
    let events = rig.events();
    let [Event::Log { code, time, at_ms }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(code, "grace_held");
    // Letter by letter: a parsed number may differ in its last digit.
    for part in [format!("\"ms\":{at_ms}"), format!("\"time\":{time}")] {
        assert!(line.contains(&part), "{part}: {line}");
    }
}

/// The text of a native field is UIKit's; yebisu hears only of confirmed
/// letters.
#[gpui::test]
fn the_search_is_open_as_long_as_uikit_shows_it(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    assert_eq!(fact(&rig.events(), "search.open"), Some(false.into()));
    let fake = search::install_fake(&rig.view, rig.cx);
    search::tap_magnifier(rig.cx);
    search::push(&fake, rig.cx, SearchEvent::Opened);
    pretend::uikit(Some(Sample {
        search: Some(NativeField {
            text: "にほ".into(),
            marked: Some(("にほ".into(), 0)),
            selected: Some((2, 2)),
            place: Rect {
                x: 10.0,
                y: 60.0,
                w: 300.0,
                h: 36.0,
            },
        }),
        ..Sample::default()
    }));
    rig.frame();
    let open = rig.events();
    assert_eq!(fact(&open, "search.open"), Some(true.into()));
    assert_eq!(fact(&open, "search.query"), Some("にほ".into()));
    assert_eq!(fact(&open, "search.marked"), Some("にほ".into()));
    assert_eq!(fact(&open, "sidebar.filter"), None, "nothing is confirmed");
    search::push(
        &fake,
        rig.cx,
        SearchEvent::Dismissed(DismissReason::SwipedDown),
    );
    pretend::uikit(Some(Sample::default()));
    rig.frame();
    let closed = rig.events();
    assert_eq!(fact(&closed, "search.open"), Some(false.into()));
    assert_eq!(fact(&closed, "search.closed_by"), Some("swipe".into()));
    assert_eq!(fact(&closed, "search.query"), Some(Value::Null));
    pretend::uikit(None);
}

/// A hidden app that reads nothing stands still.
#[gpui::test]
fn what_hidden_hosts_send_is_counted_when_it_is_read(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let heard = |rig: &mut Rig<'_>| {
        std::thread::sleep(Duration::from_millis(1010));
        pulse();
        fact(&rig.events(), "mode.heard.h1")
    };
    assert_eq!(heard(&mut rig), None, "the app is in front");
    lifecycle(gpui::AppLifecyclePhase::Background);
    pulse();
    let first = fact(&rig.events(), "mode.heard.h1").unwrap_or_else(|| panic!("no count"));
    assert!(first.as_u64() > Some(0), "{first}");
    assert_eq!(heard(&mut rig), None, "nothing came");
    let generation = rig
        .view
        .read_with(rig.cx, |this, _| this.terminal.link.generation);
    core::heard(generation, 2);
    let more = first.as_u64().map(|count| json!(count + 2));
    assert_eq!(heard(&mut rig), more);
}

#[gpui::test]
fn conditions_are_read_where_they_are_in_force(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    let first = rig.events();
    for (name, value) in [
        ("mode.select_mode", json!(false)),
        ("mode.input_paused", json!(false)),
        ("mode.options.drag_select", json!(true)),
        ("mode.options.option_key", json!("native")),
        ("mode.settings.section", Value::Null),
    ] {
        assert_eq!(fact(&first, name), Some(value), "{name}");
    }
    rig.select_first_word();
    let cell = rig.events();
    assert_eq!(fact(&cell, "selecting"), Some(true.into()));
    assert_eq!(
        fact(&cell, "mode.select_mode"),
        None,
        "a selection is no mode"
    );
    rig.ui(|this, _, cx| {
        this.terminal.input.options.option_alt = true;
        this.handoff.selection = None;
        this.toggle_selection();
        cx.notify();
    });
    rig.frame();
    let changed = rig.events();
    assert_eq!(fact(&changed, "mode.select_mode"), Some(true.into()));
    assert_eq!(
        fact(&changed, "mode.options.option_key"),
        Some("alt".into())
    );
    rig.ui(|this, window, cx| this.begin_settings_modal(window, cx));
    rig.frame();
    let open = rig.events();
    assert!(fact(&open, "mode.settings.section").is_some_and(|page| page.is_string()));
}

/// A composition in the terminal is where UIKit's own unmark finds it.
#[gpui::test]
fn the_carets_place_is_gpuis_question(cx: &mut TestAppContext) {
    use yebisu_check::event::{Asker, Shape};
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.mark("kyouha", 2..2);
    rig.ask(2..2);
    rig.ask(2..2);
    let asked: Vec<_> = rig
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Candidate {
                range,
                asked_by,
                offered,
                painted,
                shape,
                field,
                ..
            } => Some((range, asked_by, offered, painted, shape, field)),
            _ => None,
        })
        .collect();
    let [((2, 2), Asker::Gpui, offered, Some(painted), shape, field)] = asked[..] else {
        panic!("{asked:?}");
    };
    assert!(
        (offered.x - painted.x).abs() < 0.5 && painted.h > 0.0,
        "{asked:?}"
    );
    assert_eq!((shape, field), (Some(Shape::Clause), Some(FIELD)));
    // Under "Candidate: Caret" the painted clause stays as wide as it is.
    rig.ui(|this, _, _| this.terminal.input.options.caret_anchor = true);
    rig.ui(|this, window, cx| {
        this.replace_and_mark_text_in_range(None, "kyouhani", Some(2..6), window, cx);
    });
    rig.ask(2..6);
    let clause = rig
        .events()
        .into_iter()
        .rev()
        .find_map(|event| match event {
            Event::Candidate {
                range: (2, 6),
                offered,
                painted: Some(painted),
                shape,
                ..
            } => Some((offered.w, painted.w, shape)),
            _ => None,
        });
    let (offered, painted, shape) = clause.unwrap_or_else(|| panic!("no answer"));
    assert!(offered < 10.0 && painted > 30.0, "{offered} {painted}");
    assert_eq!(shape, Some(Shape::Caret));
}

/// Only iPadOS's own Wi-Fi counts, whatever else has an address, and it is told when
/// it changes and once to each new tape.
#[test]
fn the_wifi_is_told_when_it_changes() {
    let _turn = tap::tests::turn();
    let tape = tap::Tape::start();
    let told = |tape: &tap::Tape| -> Vec<Value> {
        let events = tape.take().into_iter();
        let facts = events.filter_map(|(_, event)| match event {
            Event::Screen { key, value } if key == "system.wifi" => Some(value),
            _ => None,
        });
        facts.collect()
    };
    let up = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        system::network::tell(names.into_iter());
    };
    system::network::afresh();
    up(&["lo0", "en0"]);
    up(&["en0", "lo0"]);
    up(&["lo0", "en2", "pdp_ip0"]);
    up(&["lo0"]);
    assert_eq!(told(&tape), [json!(true), json!(false)]);
    system::network::afresh();
    up(&["lo0"]);
    assert_eq!(told(&tape), [json!(false)]);
    system::locked(true);
    let locked = tape.take().into_iter().any(|(_, event)| {
        matches!(event, Event::Screen { key, value } if key == "system.locked" && value == true)
    });
    assert!(locked);
    // This machine has an address on some interface, and its list can be read.
    let loops = system::network::interfaces();
    assert!(loops.iter().any(|name| name.starts_with("lo")), "{loops:?}");
}

//! The buttons, pages and lines that a gesture names, so that the card keeps clear of
//! them and a finger is known to have hit the right one. Each is looked for where the
//! app draws it, in front of everything or under what lies over it.
use super::{
    cells_of,
    rig::{Rig, h1},
};
use crate::{app::Smoke, device_check::prepared, palette::Entry, settings_pages::Page};
use gpui::{TestAppContext, px, size};
use serde_json::{Value, json};
use yebisu_check::event::{Event, Rect};

/// What of `name` can be seen in the last frame: its text, and where.
fn seen<'a>(events: &'a [Event], name: &str) -> Option<(Option<&'a str>, Rect)> {
    let last = events.iter().rev().find_map(|event| match event {
        Event::Drawn {
            part,
            text,
            rect,
            covered,
            ..
        } if part == name => Some((text.as_deref(), *rect, *covered)),
        _ => None,
    });
    let (text, rect, covered) = last?;
    rect.filter(|rect| !covered && !rect.is_empty())
        .map(|rect| (text, rect))
}

/// All parts as they are painted now.
fn drawn(rig: &mut Rig<'_>, change: impl FnOnce(&mut Smoke)) -> Vec<Event> {
    rig.ui(|this, _, cx| {
        change(this);
        cx.notify();
    });
    rig.frame();
    rig.frame();
    rig.events();
    super::afresh();
    rig.ui(|_, _, cx| cx.notify());
    rig.frame();
    rig.events()
}

#[track_caller]
fn all_seen(events: &[Event], names: &[&str]) {
    for name in names {
        assert!(seen(events, name).is_some(), "{name} cannot be seen");
    }
}

fn last(events: &[Event], name: &str) -> Option<Value> {
    events.iter().rev().find_map(|event| match event {
        Event::Screen { key, value } if key == name => Some(value.clone()),
        _ => None,
    })
}

#[gpui::test]
fn the_buttons_around_the_terminal_are_parts(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let events = drawn(&mut rig, |this| this.setup.hosts = vec![h1()]);
    all_seen(
        &events,
        &[
            "sidebar.collapse",
            "sidebar.hosts",
            "sidebar.search",
            "sidebar.settings",
            "status_shortcuts",
        ],
    );
    assert_eq!(
        seen(&events, "sidebar.hosts").and_then(|(text, _)| text),
        Some("Hosts")
    );
    // Under the sheet of the hosts they are painted and cannot be seen.
    let events = drawn(&mut rig, |this| {
        this.shell.hosts_sheet.open_list();
        this.shell.hosts_sheet.over_terminal = true;
    });
    all_seen(&events, &["dialog:hosts.close", "dialog:hosts.add"]);
}

#[gpui::test]
fn the_form_of_a_host_has_parts(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.ui(|this, _, cx| {
        this.hosts_open_add(crate::shell::add_host::SheetMode::Add, "", cx);
    });
    let events = drawn(&mut rig, |_| ());
    all_seen(
        &events,
        &[
            "dialog:add_host.cancel",
            "dialog:add_host.connect",
            "dialog:add_host.host",
            "dialog:add_host.scan",
        ],
    );
    // What the owner types there is no part's text.
    let text = seen(&events, "dialog:add_host.host").and_then(|(text, _)| text);
    assert_eq!(text, None);
}

/// Every control that a gesture taps in the settings, on its page.
#[gpui::test]
fn the_controls_of_the_settings_are_parts(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.cx.simulate_resize(size(px(1376.), px(1032.)));
    rig.settle();
    let root = crate::device_check::bench_tests::scratch("controls");
    rig.ui(|this, window, cx| {
        let host = crate::settings::SettingsHost::open(root);
        this.settings = Some(host.unwrap_or_else(|e| panic!("settings: {e}")));
        this.begin_settings_modal(window, cx);
    });
    for (page, parts) in [
        (
            Page::Fonts,
            vec![
                "setting:board",
                "setting:font-larger",
                "setting:font-smaller",
            ],
        ),
        (Page::Appearance, vec!["setting:theme-high-contrast"]),
        (Page::Input, vec![]),
    ] {
        rig.ui(|this, _, cx| this.show_settings_page(page, cx));
        let events = drawn(&mut rig, |_| ());
        all_seen(&events, &["settings.done", "settings.section:input"]);
        for part in parts {
            let painted = events.iter().any(|event| {
                matches!(event, Event::Drawn { part: name, rect: Some(_), .. } if name == part)
            });
            assert!(painted, "{part} is not on {}", page.id());
        }
    }
}

/// The parts of the palette's foot, and two of a kind told apart: the second edit bar
/// in one frame has a name of its own, so "exactly one" can be asked.
#[gpui::test]
fn the_foot_of_the_palette_has_parts_and_twins_are_told(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.ui(|this, window, cx| {
        let opened = this.toggle_palette_from(window, cx, Entry::Overflow);
        opened.unwrap_or_else(|e| panic!("{e}"));
    });
    let events = drawn(&mut rig, |_| ());
    all_seen(
        &events,
        &["palette.hint", "palette.settings", "palette.close"],
    );
    let parts = |count: usize| {
        let place = gpui::Bounds::new(gpui::point(px(10.), px(10.)), size(px(50.), px(20.)));
        super::with(|state| {
            state.parts.begin();
            for _ in 0..count {
                state.add(("edit_bar".into(), None), None, None, place, &place);
            }
        });
        super::frame_done();
    };
    rig.events();
    parts(1);
    assert!(seen(&rig.events(), "edit_bar#2").is_none());
    parts(2);
    assert!(seen(&rig.events(), "edit_bar#2").is_some());
}

/// The status line's whole text is a fact for a practice host and for no other.
#[gpui::test]
fn the_status_is_told_in_full_for_a_practice_host_only(cx: &mut TestAppContext) {
    let _turn = crate::device_check::tap::tests::turn();
    for (address, wanted) in [
        (h1(), json!("Text input paused · tap terminal to type")),
        ("owner@example.test".to_owned(), json!("withheld")),
    ] {
        let mut rig = Rig::in_turn(cx, &address);
        rig.ui(|this, _, cx| {
            this.terminal.input.reject_mark("に");
            this.retirement.reason = None;
            cx.notify();
        });
        rig.frame();
        rig.frame();
        assert_eq!(last(&rig.events(), "mode.status"), Some(wanted));
        rig.leave();
    }
}

/// A host of the prepared visit is recorded as `x1`. Its address is the owner's and
/// stays out of everything, also out of a fact that would name it.
#[gpui::test]
fn the_prepared_host_is_recorded_by_its_name_and_never_by_address(cx: &mut TestAppContext) {
    let address = "somebody@mac-of-the-owner:4022";
    prepared::tests::pretend(Some(prepared::Prepared {
        x1: address.into(),
        ..Default::default()
    }));
    let mut rig = Rig::new(cx, address);
    rig.ui(|this, _, cx| {
        this.setup.hosts = vec![address.to_owned()];
        cx.notify();
    });
    rig.frame();
    rig.down("x", false);
    rig.up("x");
    rig.frame();
    let events = rig.events();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Link { host, .. } if host == "x1"))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Frame { host, .. } if host == "x1"))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Key { chord, .. } if chord == "x"))
    );
    for event in &events {
        let text = serde_json::to_string(event).unwrap_or_default();
        for name in ["mac-of-the-owner", "somebody"] {
            assert!(!text.contains(name), "{name} is in {text}");
        }
    }
    prepared::tests::pretend(None);
}

/// A text that stands on the screen is found by its cells, the last one of several.
#[gpui::test]
fn a_text_is_found_on_the_painted_terminal(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.frame();
    assert_eq!(cells_of("no such text"), None);
    assert_eq!(cells_of(""), None);
    let word = rig.view.read_with(rig.cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let frame = &surface.unwrap_or_else(|| panic!("no surface")).frame;
        let cells = frame.cells.iter().take(3).map(|cell| cell.symbol.as_str());
        cells.collect::<String>()
    });
    assert!(!word.trim().is_empty());
    assert!(cells_of(&word).is_some());
}

/// The replacement of the text client, by the numbers of its requests: one that ends
/// with an older request than the newest is `behind`.
#[gpui::test]
fn the_replacement_of_a_text_client_is_told(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.ui(|this, _, _| {
        this.terminal.input.reject_mark("に");
        this.controlled_text_retirement();
    });
    let events = rig.events();
    let serial = last(&events, "text_client.requested");
    assert!(serial.is_some());
    assert_eq!(last(&events, "text_client.completed"), serial);
    assert_eq!(last(&events, "text_client.behind"), Some(json!(0)));
    assert_eq!(last(&events, "text_client.old"), Some(json!(40)));
    rig.ui(|this, _, _| {
        this.terminal.input.reject_mark("に");
        let ticket = this.begin_text_retirement(41);
        let ticket = ticket.unwrap_or_else(|| panic!("no ticket"));
        this.board.selection += 1;
        assert!(!this.complete_text_retirement(&ticket, 41, 42));
    });
    let events = rig.events();
    assert_eq!(
        last(&events, "text_client.refused"),
        last(&events, "text_client.requested")
    );
    assert_eq!(last(&events, "text_client.completed"), None);
}

/// The session's own text with a part replaced by what the gesture asks for is told,
/// so that a claim can read what the letter replaced. An address is not, whatever it
/// shares with that text.
#[gpui::test]
fn a_form_tells_the_prompt_with_one_part_replaced(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    super::shows("mikan momo");
    for (text, told) in [
        ("mikan momo", true),
        ("x momo", true),
        ("mikan x", true),
        ("mik", true),
        ("me@momo", false),
        ("mikan.example", false),
        ("momo", false),
    ] {
        super::afresh();
        rig.events();
        let mut input = crate::input::Input::default();
        input.set_text(text.to_owned());
        super::form("name", &input);
        super::frame_done();
        let query = last(&rig.events(), "form.name.query");
        let wanted = if told { json!(text) } else { json!("other") };
        assert_eq!(query, Some(wanted), "{text}");
    }
}

/// The row that a floating keyboard leaves free, from where the keyboard and the cells
/// really are: above it, or below one that lies at the top, and none without one.
#[gpui::test]
fn a_row_beside_the_keyboard_is_free_of_it(cx: &mut TestAppContext) {
    use super::{native::Sample, native::pretend, row_beside_keyboard};
    const ROOM: u16 = 5;
    let mut rig = Rig::new(cx, &h1());
    assert_eq!(row_beside_keyboard(ROOM), None, "no keyboard");
    super::afresh();
    rig.frame();
    let events = rig.events();
    let high = events.iter().rev().find_map(|event| match event {
        Event::Geometry { cell, .. } => Some(cell.as_ref()?.h),
        _ => None,
    });
    let high = high.unwrap_or_else(|| panic!("no geometry"));
    // The pane itself: a frame around it takes a row.
    let panes = last(&events, "layout.panes").unwrap_or_default();
    let pane: Rect =
        serde_json::from_value(panes[0]["rect"].clone()).unwrap_or_else(|e| panic!("{panes}: {e}"));
    let mut float = |y: f32, h: f32| {
        rig.ui(|this, _, cx| {
            this.shell.fit.keyboard_placement = crate::shell::key_band::bar::Placement::Floating;
            cx.notify();
        });
        let keyboard = Rect {
            x: 400.0,
            y,
            w: 320.0,
            h,
        };
        pretend::uikit(Some(Sample {
            keyboard: Some(keyboard),
            ..Sample::default()
        }));
        rig.frame();
        rig.frame();
        let row = row_beside_keyboard(ROOM).unwrap_or_else(|| panic!("no row at {y}"));
        let top = pane.y + f32::from(row) * high;
        (row, top, top + high, keyboard)
    };
    // Between two rows of the peer's small frame, and down to below the last one.
    let (_, _, bottom, keyboard) = float(pane.y + 8.4 * high, 900.0);
    assert!(
        bottom <= keyboard.y + 1.0 && bottom > keyboard.y - high - 1.0,
        "{bottom} is not right above {keyboard:?}, {high} high, in {pane:?}"
    );
    let (row, top, _, keyboard) = float(pane.y + 20.0, 6.0 * high);
    assert!(row >= ROOM);
    assert!(top >= keyboard.bottom() - 1.0 && top < keyboard.bottom() + high + 1.0);
    pretend::uikit(None);
}

/// A key of the row that yebisu does not pass on, because a text is being composed, is
/// recorded all the same: with its origin, and without a receipt.
#[gpui::test]
fn a_key_of_the_row_over_marked_text_is_recorded(cx: &mut TestAppContext) {
    use crate::shell::key_band::Action;
    use yebisu_check::event::{KeyPhase, Origin, Outcome};
    let mut rig = Rig::new(cx, &h1());
    rig.mark("たん", 0..2);
    rig.events();
    rig.received();
    for key in ["escape", "right"] {
        rig.ui(|this, window, cx| this.press_key_band(Action::Key(key), window, cx));
        rig.frame();
        let keys: Vec<(KeyPhase, String, Origin, Outcome)> = rig
            .events()
            .into_iter()
            .filter_map(|event| match event {
                Event::Key {
                    phase,
                    chord,
                    origin,
                    outcome,
                    ..
                } => Some((phase, chord, origin, outcome)),
                _ => None,
            })
            .collect();
        let wanted = (
            KeyPhase::Down,
            key.to_owned(),
            Origin::KeyBar,
            Outcome::Swallowed,
        );
        assert_eq!(keys, [wanted]);
    }
    assert!(rig.received().is_empty());
}

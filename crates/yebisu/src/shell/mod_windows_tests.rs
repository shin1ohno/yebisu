//! A mod's window over the terminal: moved, resized, kept and in reach.
use super::*;
use crate::{
    mock_peer,
    mod_view::{
        EventKind, Session,
        fixtures::{callback, dim, manifest, overlay_window, picture, publication, with},
        load_guard::LoadGuard,
    },
};
use gpui::{
    Bounds, Entity, Modifiers, TestAppContext, TouchEvent, TouchId, VisualTestContext, point, size,
};
use std::time::{Duration, Instant};
use yebisu_mod_wire::{Argument, Component, Op};

#[path = "mod_windows_tests/names.rs"]
mod names;

fn terminal(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (client, _) = mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1000.), px(700.)));
    view.update(cx, |this, _| {
        this.select_host("mod-window");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some()
    }) {
        assert!(Instant::now() < deadline, "no terminal");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    (view, cx)
}

/// Publication `pub_rev`: a docked line, and the window `notes` with a button
/// when it is `open`.
fn publish(view: &Entity<Smoke>, cx: &mut VisualTestContext, pub_rev: u64, open: bool) {
    let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
    let publish = publication(pub_rev, pub_rev * 10, docked).unwrap();
    let place = |name: &str, value: f64| Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Number(value)],
    };
    let publish = if open {
        let root = vec![
            place("w", 400.),
            place("h", 300.),
            place("left", 550.),
            place("top", 350.),
        ];
        let button = vec![dim("w", 80.), dim("h", 44.), callback("on_click", 9)];
        let nodes = vec![
            with(Component::VFlex, None, &[1], root),
            with(Component::Button, Some("Save"), &[], button),
        ];
        overlay_window(publish, ("notes", "Notes", true), nodes).unwrap()
    } else {
        publish
    };
    let scene = Session::new().unwrap().adopt(publish);
    view.update(cx, |this, cx| {
        this.install_mod_scene(scene);
        assert_eq!(this.shell.mod_view.error, None);
        cx.notify();
    });
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, part: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(part)
        .unwrap_or_else(|| panic!("{part} is not painted"))
}

fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    let Bounds { origin, size } = bounds;
    [origin.x, origin.y, size.width, size.height].map(f32::from)
}

fn drag(cx: &mut VisualTestContext, part: &'static str, by: (f32, f32)) {
    let from = drawn(cx, part).center();
    let to = from + point(px(by.0), px(by.1));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn inside(cx: &mut VisualTestContext, width: f32, height: f32) {
    let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
    for part in ["mod-window-notes-title", "mod-window-notes-corner"] {
        let part_bounds = drawn(cx, part);
        assert_eq!(part_bounds.intersect(&window), part_bounds, "{part}");
        assert!(part_bounds.size.width > px(0.), "{part}");
    }
}

#[gpui::test]
fn issue_849_a_mods_window_is_resized_kept_and_never_out_of_reach(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    let window = "mod-window-notes";
    assert_eq!(rect(drawn(cx, window)), [550., 350., 400., 300.]);
    drag(cx, "mod-window-notes-corner", (-100., -50.));
    let resized = [550., 350., 300., 250.];
    assert_eq!(rect(drawn(cx, window)), resized);
    // Another publication leaves it, and so does opening it again.
    publish(&view, cx, 2, true);
    assert_eq!(rect(drawn(cx, window)), resized);
    publish(&view, cx, 3, false);
    assert!(cx.debug_bounds(window).is_none());
    publish(&view, cx, 4, true);
    assert_eq!(rect(drawn(cx, window)), resized);
    // Its title moves it, and it stops at the edge.
    drag(cx, "mod-window-notes-title", (-50., 20.));
    assert_eq!(rect(drawn(cx, window)), [500., 370., 300., 250.]);
    drag(cx, "mod-window-notes-title", (900., 900.));
    inside(cx, 1000., 700.);
    // The app's window becomes smaller, as in Stage Manager.
    cx.simulate_resize(size(px(600.), px(500.)));
    cx.run_until_parked();
    inside(cx, 600., 500.);
    assert_eq!(rect(drawn(cx, window))[2..], [300., 250.]);
    cx.simulate_resize(size(px(260.), px(200.)));
    cx.run_until_parked();
    inside(cx, 260., 200.);
}

#[gpui::test]
fn issue_849_a_finger_resizes_the_window_and_the_terminal_keeps_out(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    let from = drawn(cx, "mod-window-notes-corner").center();
    let steps = [
        (TouchPhase::Started, 0.),
        (TouchPhase::Moved, -30.),
        (TouchPhase::Moved, -60.),
        (TouchPhase::Ended, -60.),
    ];
    for (phase, by) in steps {
        cx.simulate_event(TouchEvent {
            id: TouchId(3),
            phase,
            position: from + point(px(by), px(by)),
            predicted_position: None,
            force: None,
        });
        cx.run_until_parked();
    }
    let window = "mod-window-notes";
    assert_eq!(rect(drawn(cx, window)), [550., 350., 340., 240.]);
    view.update(cx, |this, _| {
        assert!(this.shell.mod_windows.drag.is_none());
        assert!(this.handoff.selection.is_none(), "no selection under it");
    });
    // A tap in it is the mod's.
    let at = drawn(cx, window).origin + point(px(20.), px(metric::TOUCH + 20.));
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    let events = view.update(cx, |this, _| {
        assert!(this.handoff.selection.is_none(), "no selection under it");
        assert_eq!(this.shell.mod_view.events.len(), 0);
        this.shell.mod_windows.open[0].state.events.drain()
    });
    let sent: Vec<_> = events
        .iter()
        .map(|event| (event.generation, event.target, event.callback, event.kind))
        .collect();
    assert_eq!(sent, [(11, 1, 9, EventKind::Click)]);
    // Close holds until the person asks for the window.
    let close = drawn(cx, "mod-window-notes-close").center();
    cx.simulate_click(close, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds(window).is_none());
    publish(&view, cx, 2, true);
    assert!(cx.debug_bounds(window).is_none());
    publish(&view, cx, 3, false);
    publish(&view, cx, 4, true);
    assert!(cx.debug_bounds(window).is_none());
    reopen(&view, cx);
    assert_eq!(rect(drawn(cx, window)), [550., 350., 340., 240.]);
}

/// The person asks for the mod's closed windows.
fn reopen(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| this.reopen_mod_windows("fixture", cx));
    cx.run_until_parked();
}

/// Publishes the window `notes` for the copy `copy` of the mod "Notes".
fn publish_copy(view: &Entity<Smoke>, cx: &mut VisualTestContext, copy: &str, pub_rev: u64) {
    let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
    let nodes = vec![with(Component::Text, Some("in it"), &[], vec![])];
    let mut publish = publication(pub_rev, pub_rev * 10, docked)
        .and_then(|publish| overlay_window(publish, ("notes", "", true), nodes))
        .unwrap();
    publish.overlays_full[0].copy = copy.into();
    let scene = Session::of_copy(copy, "Notes")
        .unwrap()
        .adopt(publish)
        .unwrap();
    view.update(cx, |this, cx| {
        this.install_mod_scene(Ok(scene));
        cx.notify();
    });
    cx.run_until_parked();
}

fn go(view: &Entity<Smoke>, cx: &mut VisualTestContext, space: &str) {
    view.update(cx, |this, cx| {
        let snapshot = this.terminal.live.snapshot.as_mut().unwrap();
        Arc::make_mut(snapshot).focused_workspace_id = Some(space.into());
        cx.notify();
    });
    cx.run_until_parked();
}

fn visible(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<EventKind> {
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    events.iter().map(|event| event.kind).collect()
}

#[gpui::test]
fn a_mod_that_is_turned_off_has_no_windows(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    let window = "mod-window-notes";
    drag(cx, "mod-window-notes-title", (-50., 0.));
    let place = rect(drawn(cx, window));
    let switch = |off: bool, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| this.switch_mod("fixture", off, cx));
        cx.run_until_parked();
    };
    switch(true, cx);
    assert!(cx.debug_bounds(window).is_none());
    publish(&view, cx, 2, true);
    assert!(cx.debug_bounds(window).is_none(), "a publication opened it");
    assert_eq!(visible(&view, cx), [EventKind::Visible(false)]);
    switch(false, cx);
    assert_eq!(rect(drawn(cx, window)), place);
}

#[gpui::test]
fn a_window_stays_with_the_space_it_was_opened_in(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    go(&view, cx, "w1");
    publish(&view, cx, 1, true);
    let window = "mod-window-notes";
    // The keys are in the window when the person leaves.
    cx.update(|gpui, cx| {
        let focus = view.read(cx).shell.mod_windows.open[0].state.focus.clone();
        focus.unwrap().focus(gpui, cx);
    });
    go(&view, cx, "w2");
    assert!(cx.debug_bounds(window).is_none(), "in another space");
    assert!(cx.debug_bounds("shell-mod-dock").is_some());
    let terminal = cx.update(|gpui, cx| view.read(cx).terminal_focus.is_focused(gpui));
    assert!(terminal, "the keys went with the window");
    go(&view, cx, "w1");
    assert!(cx.debug_bounds(window).is_some());
    // Closed here, it stays closed here.
    let close = drawn(cx, "mod-window-notes-close").center();
    cx.simulate_click(close, Modifiers::none());
    cx.run_until_parked();
    for space in ["w2", "w1"] {
        go(&view, cx, space);
        assert!(cx.debug_bounds(window).is_none(), "{space}");
    }
}

#[gpui::test]
fn a_mod_with_a_window_is_seen_without_its_panel(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.toggle_mod_panel("fixture", window, cx));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("shell-mod-dock").is_none());
    assert!(cx.debug_bounds("mod-window-notes").is_some());
    assert_eq!(visible(&view, cx), []);
    let close = drawn(cx, "mod-window-notes-close").center();
    cx.simulate_click(close, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(visible(&view, cx), [EventKind::Visible(false)]);
}

#[gpui::test]
fn two_copies_of_one_mod_have_a_window_each(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish_copy(&view, cx, "notes-1", 1);
    publish_copy(&view, cx, "notes-2", 1);
    let open = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let open = this.shell.mod_windows.open.iter();
            open.map(|open| (open.key.0.clone(), open.name.clone()))
                .collect::<Vec<_>>()
        })
    };
    let named = |copy: &str| (copy.to_owned(), "Notes".to_owned());
    assert_eq!(open(&view, cx), [named("notes-1"), named("notes-2")]);
    view.update(cx, |this, cx| this.switch_mod("notes-1", true, cx));
    cx.run_until_parked();
    assert_eq!(open(&view, cx), [named("notes-2")]);
}

/// The bar of the mod "Notes" for a window titled `title`, `width` wide.
fn titled(cx: &mut TestAppContext, title: &str, width: f64) -> (Bounds<Pixels>, String) {
    named(cx, "Notes", title, width)
}

/// The place of the name in the bar, and what the window is called.
fn named(cx: &mut TestAppContext, name: &str, title: &str, width: f64) -> (Bounds<Pixels>, String) {
    let (view, cx) = terminal(cx);
    let place = Op::ParamStyle {
        name: "w".into(),
        args: vec![Argument::Number(width)],
    };
    let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
    let nodes = vec![with(Component::Text, Some("in it"), &[], vec![place])];
    let publish = publication(1, 10, docked)
        .and_then(|publish| overlay_window(publish, ("notes", title, true), nodes))
        .unwrap();
    let scene = Session::named(name).unwrap().adopt(publish);
    view.update(cx, |this, cx| {
        this.install_mod_scene(scene);
        cx.notify();
    });
    cx.run_until_parked();
    let bar = drawn(cx, "mod-window-notes-title");
    let name = drawn(cx, "mod-window-notes-mod");
    assert_eq!(name.intersect(&bar), name, "the name left the bar");
    let close = drawn(cx, "mod-window-notes-close");
    assert!(name.right() <= close.left(), "the name is over Close");
    let words = cx.debug_bounds("mod-window-notes-words");
    if let Some(words) = words.filter(|words| words.size.width > px(0.)) {
        assert!(words.left() > name.right(), "the title is over the name");
        assert!(words.right() <= close.left(), "the title is over Close");
    }
    let spoken = view.read_with(cx, |this, _| this.shell.mod_windows.open[0].spoken());
    (name, spoken)
}

#[gpui::test]
fn a_window_names_its_mod_before_the_mods_own_title(cx: &mut TestAppContext) {
    let (alone, spoken) = titled(cx, "", 400.);
    assert_eq!(spoken, "Notes");
    // Neither its length nor another mod's name in it moves the name.
    for title in ["Build log", "Changes", &"long title ".repeat(40)] {
        for width in [400., 160.] {
            let (name, spoken) = titled(cx, title, width);
            assert_eq!(name.size, alone.size, "{title}, {width}");
            assert!(spoken.starts_with("Notes: "), "{spoken}");
            assert!(spoken.contains(title.get(..7).unwrap()), "{spoken}");
        }
    }
}

/// A long name is cut at Close, which stays in reach.
#[gpui::test]
fn a_long_name_leaves_room_for_close(cx: &mut TestAppContext) {
    named(cx, &"W".repeat(24), "Build log", 160.);
}

#[gpui::test]
fn a_title_that_is_the_mods_name_is_said_once(cx: &mut TestAppContext) {
    for title in ["Notes", " Notes\u{200b}\n", "\u{202e}"] {
        let (_, spoken) = titled(cx, title, 400.);
        assert_eq!(spoken, "Notes", "{title:?}");
    }
}

/// A mod without a name goes by its ID, as in the Mods list.
#[test]
fn a_mod_is_called_the_same_everywhere() {
    assert_eq!(mod_label(Some("Notes"), "c1"), "Notes");
    assert_eq!(mod_label(None, "c1"), "c1");
    assert_eq!(mod_label(Some("\u{202e}"), "c1"), "Mod");
}

#[gpui::test]
fn issue_2093_the_marker_stands_until_a_window_is_drawn(cx: &mut TestAppContext) {
    let name = format!("yebisu-mod-window-loading-{}", std::process::id());
    let root = std::env::temp_dir().join(name);
    std::fs::remove_dir_all(&root).ok();
    let marks = || std::fs::read_dir(&root).map_or(0, Iterator::count);
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    // The panel is closed: only the window is on the screen.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.toggle_mod_panel("fixture", window, cx));
    });
    cx.run_until_parked();
    let guard = LoadGuard::new(root.clone(), "fixture");
    let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
    guard
        .begin(&publication(2, 20, docked).unwrap(), false)
        .unwrap();
    // The end of a frame's building is before its painting.
    let waits = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let loading = &mut this.shell.mod_panels.loading;
            loading.waiting.push(("fixture".into(), guard));
            this.settle_mod_region(window, cx);
            cx.notify();
            this.shell.mod_panels.loading.waiting.len()
        })
    });
    assert_eq!((waits, marks()), (1, 1), "safe before it was painted");
    cx.run_until_parked();
    assert_eq!(marks(), 0);
    std::fs::remove_dir_all(&root).ok();
}

/// Publication `pub_rev` with the window `notes` of `nodes`.
fn publish_window(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    pub_rev: u64,
    title: &str,
    nodes: Vec<yebisu_mod_wire::Node>,
) {
    let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
    let publish = publication(pub_rev, pub_rev * 10, docked).unwrap();
    let mut publish = overlay_window(publish, ("notes", title, true), nodes).unwrap();
    publish.asset_manifests = vec![manifest("pic").unwrap()];
    let scene = Session::new().unwrap().adopt(publish);
    view.update(cx, |this, cx| {
        this.install_mod_scene(scene);
        assert_eq!(this.shell.mod_view.error, None);
        cx.notify();
    });
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, part: &'static str) {
    let at = drawn(cx, part).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn terminal_focused(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window))
}

#[gpui::test]
fn issue_849_a_closed_window_gives_back_its_pictures_and_the_keys(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let nodes = || {
        let keys = vec![
            dim("w", 80.),
            dim("h", 44.),
            callback("on_click", 9),
            callback("on_key_down", 10),
        ];
        vec![
            with(Component::VFlex, None, &[1, 2], vec![]),
            with(Component::Button, Some("Type"), &[], keys),
            picture(Component::Image, "pic", vec![dim("size", 50.)]).unwrap(),
        ]
    };
    // Closed by the person, then by the mod.
    for by_mod in [false, true] {
        let first = if by_mod { 3 } else { 1 };
        publish_window(&view, cx, first, "Notes", nodes());
        reopen(&view, cx);
        cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
        let pictures = view.update(cx, |this, _| {
            this.shell.mod_windows.open[0].state.pictures.clone()
        });
        assert_eq!(pictures.held().0, 1);
        // The dock's own node 1 does not exist, so this is the window's.
        press(cx, "mod-node-1");
        assert!(!terminal_focused(&view, cx), "the button takes keys");
        if by_mod {
            publish(&view, cx, 4, false);
        } else {
            press(cx, "mod-window-notes-close");
        }
        assert!(cx.debug_bounds("mod-window-notes").is_none());
        assert_eq!(pictures.held(), (0, 0));
        assert!(terminal_focused(&view, cx), "by the mod: {by_mod}");
        publish(&view, cx, first + 1, false);
    }
}

#[gpui::test]
fn issue_849_a_window_of_a_refused_publication_takes_no_input(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    let at = drawn(cx, "mod-window-notes").origin + point(px(20.), px(metric::TOUCH + 20.));
    let mut clicks = |refused: bool| {
        view.update(cx, |this, cx| {
            if refused {
                this.install_mod_scene(Err(mod_view::Error::NoView));
            }
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        view.update(cx, |this, _| {
            this.shell.mod_windows.open[0].state.events.drain().len()
        })
    };
    assert_eq!(clicks(false), 1);
    assert_eq!(clicks(true), 0);
}

#[gpui::test]
fn issue_849_a_window_of_any_size_can_be_closed(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let title = "A long\ntitle ".repeat(400);
    let sizes = [(0.1, -1e6), (1e6, 1e6), (1e6, -1e6), (0.1, 1e6)];
    for (round, (side, place)) in (0_u64..).zip(sizes) {
        let place = |name: &str| Op::ParamStyle {
            name: name.into(),
            args: vec![Argument::Number(place)],
        };
        let root = vec![dim("w", side), dim("h", side), place("left"), place("top")];
        let nodes = vec![with(Component::Div, None, &[], root)];
        publish_window(&view, cx, round * 2 + 1, &title, nodes);
        reopen(&view, cx);
        inside(cx, 1000., 700.);
        press(cx, "mod-window-notes-close");
        assert!(cx.debug_bounds("mod-window-notes").is_none(), "{side}");
        publish(&view, cx, round * 2 + 2, false);
    }
}

#[gpui::test]
fn issue_849_a_closed_window_stays_closed_until_the_person_opens_it(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    let window = "mod-window-notes";
    drag(cx, "mod-window-notes-title", (-50., 0.));
    let place = rect(drawn(cx, window));
    let list = |cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.toggle_mods_overlay();
            cx.notify();
        });
        cx.run_until_parked();
    };
    list(cx);
    let offer = "shell-mods-windows-0";
    assert!(cx.debug_bounds(offer).is_none(), "nothing is closed");
    list(cx);
    press(cx, "mod-window-notes-close");
    // The mod publishes it again, leaves it out, and publishes it anew.
    for (pub_rev, open) in [(2, true), (3, false), (4, true), (5, true)] {
        publish(&view, cx, pub_rev, open);
        assert!(cx.debug_bounds(window).is_none(), "revision {pub_rev}");
    }
    list(cx);
    press(cx, offer);
    assert_eq!(rect(drawn(cx, window)), place, "where the person left it");
    list(cx);
    assert!(cx.debug_bounds(offer).is_none(), "it is open");
}

/// Issue 2155 in a mod's window: a range still dragged as the app leaves the
/// front goes, and a finished one is there after the return.
#[gpui::test]
fn issue_2155_a_drag_in_a_mods_window_ends_as_the_app_leaves(cx: &mut TestAppContext) {
    use gpui::{AppLifecyclePhase::Inactive, MouseButton};
    let (view, cx) = terminal(cx);
    let on = Op::Method {
        name: "selectable".into(),
        args: vec![Argument::Bool(true)],
    };
    let text = yebisu_mod_wire::Node {
        text_format: Some(yebisu_mod_wire::TextFormat::Markdown),
        ..with(Component::TextView, Some("one two three"), &[], vec![on])
    };
    publish_window(&view, cx, 1, "Notes", vec![text]);
    let words = drawn(cx, "mod-text-0-0");
    let row = words.center().y;
    let selects = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            this.shell.mod_windows.open[0].state.selection.is_some()
        })
    };
    for finished in [true, false] {
        let from = point(words.left() + px(2.), row);
        let to = point(words.left() + px(40.), row);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        if finished {
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
        }
        assert!(selects(&view, cx), "fixture");
        view.update(cx, |this, cx| this.lifecycle(Inactive, cx));
        assert_eq!(selects(&view, cx), finished);
    }
}

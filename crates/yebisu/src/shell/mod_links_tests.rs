//! A link in a mod's text through GPUI's own mouse, touch and key dispatch,
//! wherever a mod is drawn: only Command or the card opens it.
use super::*;
use crate::{
    mock_peer,
    mod_view::{
        EventKind, Session,
        fixtures::{callback, method, overlay_window, publication, style, with},
    },
    terminal_links::touch::{Card, Phase},
};
use gpui::{
    Bounds, ClipboardItem, Entity, Modifiers, MouseButton, ScrollDelta, Size, TestAppContext,
    TouchEvent, TouchId, VisualTestContext, point, px, size,
};
use std::time::{Duration, Instant};
use yebisu_mod_wire::{Argument, Component, Node, Op, TextFormat};

#[path = "mod_links_tests/shown.rs"]
mod shown;

const URL: &str = "https://other.example/a?token=1";
/// The link's words name another address, and two styles are in them.
const SOURCE: &str = "[https://**good**.example](https://other.example/a?token=1) and words";
const WORDS: &str = "https://good.example";
/// A link that is its own address.
const BARE: &str = "https://b.example/x and words";
/// Stands for no address: the platform keeps the last one it opened.
const NONE: &str = "none";
const TEXT: &str = "mod-text-1-0";

/// Where the mod is drawn, in a window of which size.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Dock,
    Cover,
    Window,
    CompactWindow,
}

const ALL: [At; 4] = [At::Dock, At::Cover, At::Window, At::CompactWindow];

impl At {
    fn screen(self) -> Size<Pixels> {
        match self {
            At::Dock | At::Window => size(px(1376.), px(1032.)),
            At::Cover => size(px(700.), px(900.)),
            At::CompactWindow => size(px(400.), px(800.)),
        }
    }

    fn in_window(self) -> bool {
        matches!(self, At::Window | At::CompactWindow)
    }
}

/// A box that takes taps, with the text in it.
fn nodes(source: &str, selectable: bool, root: Vec<Op>) -> Vec<Node> {
    let ops = vec![method("selectable", vec![Argument::Bool(selectable)])];
    let root = root.into_iter().chain([callback("on_click", 9)]).collect();
    vec![
        with(Component::VFlex, None, &[1], root),
        Node {
            text_format: Some(TextFormat::Markdown),
            ..with(Component::TextView, Some(source), &[], ops)
        },
    ]
}

fn publish(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    at: At,
    rev: u64,
    (source, selectable): (&str, bool),
) {
    let publish = if at.in_window() {
        let place = |name: &str, value: f64| Op::ParamStyle {
            name: name.into(),
            args: vec![Argument::Number(value)],
        };
        let root = vec![place("w", 320.), place("h", 200.)];
        let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
        let nodes = nodes(source, selectable, root);
        publication(rev, rev * 10, docked)
            .and_then(|publish| overlay_window(publish, ("notes", "", true), nodes))
    } else {
        let root = vec![style("size_full").unwrap()];
        publication(rev, rev * 10, nodes(source, selectable, root))
    };
    let scene = Session::new().unwrap().adopt(publish.unwrap());
    view.update(cx, |this, cx| {
        this.install_mod_scene(scene);
        assert_eq!(this.shell.mod_view.error, None);
        cx.notify();
    });
    cx.run_until_parked();
}

/// A connected terminal in front, and the mod's text at `at`.
fn shown(
    cx: &mut TestAppContext,
    at: At,
    selectable: bool,
) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (client, _) = mock_peer::connect_quiet().unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(at.screen());
    view.update(cx, |this, _| {
        this.select_host("mod-links");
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
    cx.update(|window, cx| {
        window.activate_window();
        view.read(cx).terminal_focus.clone().focus(window, cx);
        cx.open_url(NONE);
    });
    publish(&view, cx, at, 1, (SOURCE, selectable));
    if at == At::Cover {
        toggle(&view, cx);
        assert!(cx.debug_bounds("shell-mod-cover").is_some());
    }
    // The quiet peer never answers what a narrow window asks of the tab.
    view.update(cx, |this, cx| {
        this.terminal.navigating = None;
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

fn toggle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.toggle_mod_panel("fixture", window, cx));
    });
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not painted"))
}

/// The address opened since the mod was drawn.
fn opened(cx: &VisualTestContext) -> Option<String> {
    cx.opened_url().filter(|url| url != NONE)
}

/// On the link's words, and on the words after it.
fn on_link(cx: &mut VisualTestContext) -> Point<Pixels> {
    let text = drawn(cx, TEXT);
    point(text.left() + px(6.), text.top() + px(8.))
}

fn off_link(cx: &mut VisualTestContext) -> Point<Pixels> {
    let text = drawn(cx, TEXT);
    point(text.right() - px(6.), text.top() + px(8.))
}

fn command() -> Modifiers {
    Modifiers {
        platform: true,
        ..Modifiers::default()
    }
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_mouse_move(at, None, modifiers);
    cx.run_until_parked();
    cx.simulate_click(at, modifiers);
    cx.run_until_parked();
}

fn scroll(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-10.))),
        ..Default::default()
    });
    cx.run_until_parked();
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(7),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
}

fn finger(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
}

fn lift(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

fn card(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<Card> {
    view.update(cx, |this, _| this.terminal.url_actions.card.clone())
}

/// Holds the link and lifts.
fn show_card(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Card {
    let at = on_link(cx);
    hold(cx, at);
    lift(cx, at);
    let blocker = cx.update(|window, cx| view.read(cx).url_card_blocker(Some(window)));
    card(view, cx).unwrap_or_else(|| panic!("no card: {blocker:?}, {}", status(view, cx)))
}

/// The taps the mod is told of, wherever it is drawn.
fn taps(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(usize, EventKind)> {
    let events = view.update(cx, |this, _| {
        let mut events = this.shell.mod_windows.drain_events();
        events.extend(this.shell.mod_view.events.drain());
        events
    });
    let events = events.iter().map(|event| (event.target, event.kind));
    events
        .filter(|(_, kind)| *kind == EventKind::Click)
        .collect()
}

fn status(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.update(cx, |this, _| this.terminal_status())
}

const TAPPED: [(usize, EventKind); 1] = [(0, EventKind::Click)];

#[gpui::test]
fn a_plain_tap_on_a_link_is_the_mods_and_opens_nothing(cx: &mut TestAppContext) {
    for at in ALL {
        for selectable in [false, true] {
            let (view, cx) = shown(cx, at, selectable);
            let link = on_link(cx);
            click(cx, link, Modifiers::none());
            assert_eq!(taps(&view, cx), TAPPED, "{at:?}");
            finger(cx, link);
            assert_eq!(taps(&view, cx), TAPPED, "{at:?}");
            assert_eq!(opened(cx), None, "{at:?}");
            assert!(card(&view, cx).is_none(), "{at:?}");
        }
    }
}

#[gpui::test]
fn a_press_with_command_opens_the_link_and_reaches_nothing_else(cx: &mut TestAppContext) {
    for at in ALL {
        for selectable in [false, true] {
            let (view, cx) = shown(cx, at, selectable);
            let (link, words) = (on_link(cx), off_link(cx));
            // Off the link it is a press as any other.
            click(cx, words, command());
            assert_eq!(opened(cx), None, "{at:?}");
            assert_eq!(taps(&view, cx), TAPPED, "{at:?}");
            // The words are not the address, which shows first.
            cx.simulate_mouse_move(link, None, Modifiers::none());
            cx.run_until_parked();
            assert!(cx.debug_bounds("link-preview").is_none(), "{at:?}");
            cx.simulate_modifiers_change(command());
            cx.run_until_parked();
            let preview = drawn(cx, "link-preview");
            assert!(!preview.contains(&link), "{at:?}");
            let previewed = |this: &mut Smoke| {
                let shown = this.terminal.link_hover.previewed();
                shown.map(str::to_owned)
            };
            let shown = view.update(cx, |this, _| previewed(this));
            assert_eq!(shown.as_deref(), Some(URL), "{at:?}");
            // Off the link, scrolled away, and in a drag there is none.
            cx.simulate_mouse_move(words, None, command());
            cx.run_until_parked();
            assert!(cx.debug_bounds("link-preview").is_none(), "{at:?}");
            cx.simulate_mouse_move(link, None, command());
            cx.run_until_parked();
            assert!(cx.debug_bounds("link-preview").is_some(), "{at:?}");
            scroll(cx, link);
            assert!(cx.debug_bounds("link-preview").is_none(), "{at:?}");
            cx.simulate_mouse_move(link, Some(MouseButton::Left), command());
            cx.run_until_parked();
            assert!(cx.debug_bounds("link-preview").is_none(), "{at:?}");
            click(cx, link, command());
            assert_eq!(opened(cx).as_deref(), Some(URL), "{at:?}");
            assert_eq!(taps(&view, cx), [], "{at:?}");
            assert_eq!(
                status(&view, cx),
                "Opening other.example in the browser",
                "{at:?}"
            );
            view.update(cx, |this, _| {
                assert!(this.shell.mod_view.selection.is_none(), "{at:?}");
            });
        }
    }
}

#[gpui::test]
fn a_finger_asks_with_the_keyboards_command_only_while_it_is_known(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    publish(&view, cx, At::Dock, 2, (BARE, false));
    cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
    cx.run_until_parked();
    let link = on_link(cx);
    cx.simulate_modifiers_change(command());
    // Another app was in front: the key may be up by now.
    view.update(cx, |this, _| {
        this.terminal.link_hover.observe_active(false);
        this.terminal.link_hover.observe_active(true);
    });
    finger(cx, link);
    assert_eq!(opened(cx), None);
    assert_eq!(taps(&view, cx), TAPPED);
    // The keyboard speaks again, now to the mod.
    cx.update(|window, cx| {
        let focus = view.update(cx, |this, cx| this.shell.mod_view.focus_handle(cx));
        focus.focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_modifiers_change(Modifiers::none());
    cx.simulate_modifiers_change(command());
    finger(cx, link);
    assert_eq!(opened(cx), None, "no preview showed it");
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.ready_target(), Some("https://b.example/x"));
    assert_eq!(taps(&view, cx), []);
}

/// No address was seen: a finger has no hover, and a pointer can press at
/// once. The card asks, as over a pane.
#[gpui::test]
fn command_on_words_that_are_not_the_address_asks_first(cx: &mut TestAppContext) {
    for at in ALL {
        let (view, cx) = shown(cx, at, true);
        let link = on_link(cx);
        cx.simulate_click(link, command());
        cx.run_until_parked();
        assert_eq!(opened(cx), None, "{at:?}");
        let shown = card(&view, cx).unwrap_or_else(|| panic!("{at:?}: no card"));
        assert_eq!(shown.ready_target(), Some(URL), "{at:?}: no finger to lift");
        assert_eq!(taps(&view, cx), [], "{at:?}");
        let copy = drawn(cx, "url-card-copy-link").center();
        finger(cx, copy);
        assert_eq!(copied(cx).as_deref(), Some(URL), "{at:?}");
        assert!(card(&view, cx).is_none(), "{at:?}");
        assert_eq!(opened(cx), None, "{at:?}");
    }
}

#[gpui::test]
fn a_secondary_click_shows_the_card_at_once(cx: &mut TestAppContext) {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    for (button, modifiers) in [
        (MouseButton::Right, Modifiers::none()),
        (MouseButton::Left, control),
    ] {
        let (view, cx) = shown(cx, At::Dock, true);
        let link = on_link(cx);
        cx.simulate_mouse_down(link, button, modifiers);
        cx.simulate_mouse_up(link, button, modifiers);
        cx.run_until_parked();
        let shown = card(&view, cx).unwrap_or_else(|| panic!("{button:?}: no card"));
        assert_eq!(shown.ready_target(), Some(URL), "{button:?}");
        assert_eq!(taps(&view, cx), [], "{button:?}");
    }
}

/// What a link in a pane is refused for, one in a mod is refused for.
#[gpui::test]
fn an_address_with_a_password_never_opens(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    let source = "[words](https://good.example:pw@evil.example/) and more";
    publish(&view, cx, At::Dock, 2, (source, false));
    let link = on_link(cx);
    click(cx, link, command());
    assert_eq!(opened(cx), None);
    assert!(status(&view, cx).contains("user name or password"));
    let shown = show_card(&view, cx);
    assert_eq!(shown.phase(), Phase::Refused);
    let target = "https://good.example:pw@evil.example/";
    assert_eq!(shown.shown_target(), Some(target));
    let open = drawn(cx, "url-card-open").center();
    finger(cx, open);
    assert_eq!(opened(cx), None);
}

#[gpui::test]
fn a_long_press_shows_the_address_and_only_open_opens_it(cx: &mut TestAppContext) {
    for at in ALL {
        for selectable in [false, true] {
            let (view, cx) = shown(cx, at, selectable);
            let link = on_link(cx);
            hold(cx, link);
            let held = card(&view, cx).unwrap_or_else(|| panic!("{at:?}: no card"));
            assert_eq!(held.phase(), Phase::Holding, "{at:?}");
            lift(cx, link);
            let shown = card(&view, cx).unwrap_or_else(|| panic!("{at:?}: no card"));
            assert_eq!(shown.ready_target(), Some(URL), "{at:?}");
            assert_eq!(shown.shown_target(), Some(URL), "{at:?}");
            assert_eq!(shown.label.as_deref(), Some(WORDS), "{at:?}");
            assert_eq!(opened(cx), None, "{at:?}");
            // In the window, off the finger, and without the terminal's menu.
            let bounds = drawn(cx, "url-card");
            let screen = Bounds::new(point(px(0.), px(0.)), at.screen());
            assert_eq!(bounds.intersect(&screen), bounds, "{at:?}");
            assert!(!bounds.contains(&link), "{at:?}: under the finger");
            assert!(bounds.right() > link.x, "{at:?}: away from the link");
            assert!(cx.debug_bounds("url-card-copy-paste").is_none(), "{at:?}");
            let open = drawn(cx, "url-card-open").center();
            finger(cx, open);
            assert_eq!(opened(cx).as_deref(), Some(URL), "{at:?}");
            assert!(card(&view, cx).is_none(), "{at:?}");
            assert_eq!(taps(&view, cx), [], "{at:?}");
            view.update(cx, |this, _| {
                assert_eq!(this.terminal.url_actions.opened, 1, "{at:?}");
                assert!(this.shell.mod_view.selection.is_none(), "{at:?}");
            });
        }
    }
}

#[gpui::test]
fn a_card_goes_with_the_publication_it_was_read_from(cx: &mut TestAppContext) {
    type Change = fn(&Entity<Smoke>, &mut VisualTestContext, At);
    let changes: [(&str, Change); 5] = [
        ("another address", |view, cx, at| {
            publish(view, cx, at, 2, ("[x](https://evil.example)", false));
        }),
        ("the same text again", |view, cx, at| {
            publish(view, cx, at, 2, (SOURCE, false));
        }),
        ("a refused one", |view, cx, _| {
            view.update(cx, |this, cx| {
                this.shell
                    .mod_view
                    .install(Err(crate::mod_view::Error::NoView));
                cx.notify();
            });
            cx.run_until_parked();
        }),
        ("turned off", |view, cx, _| {
            view.update(cx, |this, cx| this.switch_mod("fixture", true, cx));
            cx.run_until_parked();
        }),
        ("closed", |view, cx, at| {
            if at.in_window() {
                // A press on Close would only dismiss the card.
                view.update(cx, |this, cx| {
                    this.shell.mod_windows.close_all();
                    cx.notify();
                });
                cx.run_until_parked();
            } else {
                toggle(view, cx);
            }
        }),
    ];
    for at in ALL {
        for (name, change) in changes {
            // A covered terminal is not uncovered by the mod's own item.
            if (at, name) == (At::Cover, "closed") {
                continue;
            }
            let (view, cx) = shown(cx, at, false);
            let shown = show_card(&view, cx);
            change(&view, cx, at);
            assert!(card(&view, cx).is_none(), "{at:?}, {name}");
            // Its button, pressed as it went, opens nothing.
            cx.update(|window, cx| {
                view.update(cx, |this, cx| this.url_card_open(shown.token, window, cx));
            });
            assert_eq!(opened(cx), None, "{at:?}, {name}");
        }
    }
}

/// The button is pressed before a frame could take the card away.
#[gpui::test]
fn open_checks_the_publication_itself(cx: &mut TestAppContext) {
    for at in [At::Dock, At::Window] {
        let (view, cx) = shown(cx, at, false);
        let shown = show_card(&view, cx);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let next = publication(2, 20, nodes(SOURCE, false, vec![])).unwrap();
                this.install_mod_scene(Session::new().unwrap().adopt(next));
                this.url_card_open(shown.token, window, cx);
            });
        });
        assert_eq!(opened(cx), None, "{at:?}");
        assert!(status(&view, cx).starts_with("The screen changed"));
    }
}

#[gpui::test]
fn a_press_a_scroll_or_a_key_elsewhere_closes_the_card(cx: &mut TestAppContext) {
    for at in [At::Dock, At::Window] {
        let (view, cx) = shown(cx, at, true);
        // On the text but not under the card, which is below the link.
        show_card(&view, cx);
        let words = off_link(cx);
        click(cx, words, Modifiers::none());
        assert!(card(&view, cx).is_none(), "{at:?}");
        assert_eq!(taps(&view, cx), [], "{at:?}: the press went on");
        // The next release is the terminal's own.
        view.update(cx, |this, _| assert!(!this.url_card_outside_up()));
        click(cx, words, Modifiers::none());
        assert_eq!(taps(&view, cx), TAPPED, "{at:?}");

        show_card(&view, cx);
        scroll(cx, words);
        assert!(card(&view, cx).is_none(), "{at:?}: scrolled");

        // The mod has the keys.
        cx.update(|window, cx| {
            let focus = view.update(cx, |this, cx| {
                if at == At::Window {
                    this.shell.mod_windows.focus_of("notes", cx)
                } else {
                    this.shell.mod_view.focus_handle(cx)
                }
            });
            focus.focus(window, cx);
        });
        cx.run_until_parked();
        show_card(&view, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(card(&view, cx).is_none(), "{at:?}: escape");
        assert_eq!(opened(cx), None);
    }
}

fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// Whatever refuses a card over the terminal refuses it over a mod, and then
/// the press does what it does off a link.
#[gpui::test]
fn a_long_press_without_a_card_selects_as_before(cx: &mut TestAppContext) {
    for (blocked, off, expected) in [(false, true, "words"), (true, false, "https")] {
        let (view, cx) = shown(cx, At::Dock, true);
        view.update(cx, |this, _| {
            this.handoff.copy_on_select = false;
            this.terminal.reconnect.suspended = blocked;
        });
        cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
        let at = if off { off_link(cx) } else { on_link(cx) };
        hold(cx, at);
        assert!(card(&view, cx).is_none());
        lift(cx, at);
        cx.update(|window, cx| {
            let focus = view.update(cx, |this, cx| this.shell.mod_view.focus_handle(cx));
            focus.focus(window, cx);
        });
        cx.simulate_keystrokes("cmd-c");
        assert_eq!(copied(cx).as_deref(), Some(expected));
        assert_eq!(opened(cx), None);
        assert_eq!(taps(&view, cx), []);
    }
}

/// Text that is not selectable is not selected by it either.
#[gpui::test]
fn a_long_press_without_a_card_selects_no_other_text(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    view.update(cx, |this, _| this.terminal.reconnect.suspended = true);
    let link = on_link(cx);
    hold(cx, link);
    view.update(cx, |this, _| {
        assert!(this.terminal.url_actions.card.is_none());
        assert!(this.shell.mod_view.selection.is_none());
    });
}

/// The words are the address, and a pointer that rests there needs one press.
#[gpui::test]
fn a_link_that_is_its_address_opens_with_one_press(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    publish(&view, cx, At::Dock, 2, (BARE, false));
    let link = on_link(cx);
    cx.simulate_modifiers_change(command());
    cx.simulate_mouse_move(link, None, command());
    cx.run_until_parked();
    assert!(cx.debug_bounds("link-preview").is_some());
    cx.simulate_click(link, command());
    cx.run_until_parked();
    assert_eq!(opened(cx).as_deref(), Some("https://b.example/x"));
}

/// The preview is of what the mod shows now.
#[gpui::test]
fn a_new_publication_takes_the_preview_away(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    let link = on_link(cx);
    cx.simulate_modifiers_change(command());
    cx.simulate_mouse_move(link, None, command());
    cx.run_until_parked();
    assert!(cx.debug_bounds("link-preview").is_some());
    let next = ("[x](https://evil.example) and words", false);
    publish(&view, cx, At::Dock, 2, next);
    assert!(cx.debug_bounds("link-preview").is_none());
    cx.simulate_click(link, command());
    cx.run_until_parked();
    assert_eq!(opened(cx), None, "nobody saw this address");
}

/// A new long press off the link does not leave the old card.
#[gpui::test]
fn another_long_press_takes_the_card_away(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, true);
    show_card(&view, cx);
    let words = off_link(cx);
    hold(cx, words);
    assert!(card(&view, cx).is_none());
    lift(cx, words);
}

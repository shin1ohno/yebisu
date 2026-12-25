//! App zoom: the keys, the steps, the window's limit and the terminal's size.
//! `Screen` does herdr-uikit's part: it puts the scale the last frame asked
//! for in force and gives GPUI a window that much smaller.
use super::{KEY_INTERVAL, RESIZE_HOLD, STEPS, Step, TextScale, TextScaleState};
use crate::{
    app::Smoke,
    layout::{self, STATUS_ICONS_REACH},
    palette::tests::support::{Wire, connected},
    settings::SettingsHost,
    shell::fit,
};
use gpui::{Edges, Entity, Keystroke, TestAppContext, VisualTestContext, WindowInsets, px, size};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use sheprd_commands::Command;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

impl TextScaleState {
    pub(crate) fn allow_every_step(&mut self) {
        self.limit = TextScale::all().next_back().unwrap_or_default();
    }
}

/// A window of a fixed size in points.
#[derive(Clone, Copy)]
struct Screen {
    width: f32,
    height: f32,
    /// The docked keyboard.
    keyboard: f32,
}

impl Screen {
    const fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            keyboard: 0.0,
        }
    }

    /// One frame: applies the scale asked for, then draws.
    fn frame(self, view: &Entity<Smoke>, cx: &mut VisualTestContext) {
        let scale = view.update(cx, |this, cx| {
            let scale = this.text_scale.requested.unwrap_or(1.0);
            this.text_scale.platform = scale;
            this.shell.fit.insets = Some(WindowInsets {
                safe_area: Edges {
                    top: px(24.0 / scale),
                    bottom: px(20.0 / scale),
                    ..Edges::default()
                },
                ime: Edges {
                    bottom: px(self.keyboard / scale),
                    ..Edges::default()
                },
                ..WindowInsets::default()
            });
            cx.notify();
            scale
        });
        cx.simulate_resize(size(px(self.width / scale), px(self.height / scale)));
        cx.run_until_parked();
    }
}

fn shown(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> u16 {
    view.read_with(cx, |this, _| this.text_scale.shown().percent())
}

fn choose(view: &Entity<Smoke>, cx: &mut VisualTestContext, percent: u16) {
    view.update(cx, |this, cx| {
        this.text_scale.chosen = TextScale(percent);
        cx.notify();
    });
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
    cx.executor().advance_clock(KEY_INTERVAL);
    cx.run_until_parked();
}

/// Everything the terminal's program received, up to a text typed now.
fn received(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire) -> String {
    const FENCE: &str = "zoom-fence";
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.input_port.focus.focus(window, cx);
            this.poll_terminal(cx);
            this.terminal.size = None;
            this.sync_input(None, cx);
            this.typing_is_live()
        })
    }) {
        assert!(Instant::now() < deadline, "terminal input is not ready");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.simulate_input(FENCE);
    let mut all = String::new();
    loop {
        cx.run_until_parked();
        // The peer never has the size a draw asked for.
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.sync_input(None, cx);
        });
        match wire {
            Wire::Legacy(messages) => {
                for message in messages.try_iter() {
                    if let ClientMessage::ClientShellPaneInput { events, .. } = message {
                        for event in events {
                            match event {
                                ClientPaneInputEvent::TextCommit(text) => all.push_str(&text),
                                event => all.push_str(&format!("{event:?}")),
                            }
                        }
                    }
                }
            }
            Wire::Core(writes) => {
                for (_, bytes) in writes.try_iter() {
                    all.push_str(&String::from_utf8_lossy(&bytes));
                }
            }
        }
        if let Some(before) = all.strip_suffix(FENCE) {
            return before.to_owned();
        }
        assert!(Instant::now() < deadline, "the fence is missing: {all:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn set_command_key(view: &Entity<Smoke>, cx: &mut VisualTestContext, ctrl: bool, terminal: bool) {
    view.update(cx, |this, _| {
        this.terminal.input.options.command_control = ctrl;
        this.actions.terminal_priority = terminal;
    });
}

#[gpui::test]
fn the_keys_zoom_and_reach_no_terminal(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        for (ctrl, terminal) in [(false, false), (true, false), (false, true)] {
            set_command_key(&view, cx, ctrl, terminal);
            let case = format!("core={core} ctrl={ctrl} terminal={terminal}");
            received(&view, cx, &wire);
            for (key, expected) in [
                ("cmd--", 90),
                ("cmd--", 80),
                // At the lower end the key is taken and nothing changes.
                ("cmd--", 80),
                ("cmd-=", 90),
                ("cmd-=", 100),
                ("cmd-+", 110),
                ("cmd-=", 125),
                ("cmd-=", 150),
                ("cmd-=", 175),
                ("cmd-=", 200),
                // And at the upper end.
                ("cmd-=", 200),
                ("cmd--", 175),
                ("cmd-0", 100),
                ("cmd-0", 100),
            ] {
                press(cx, key);
                assert_eq!(shown(&view, cx), expected, "{case} {key}");
            }
            assert_eq!(received(&view, cx, &wire), "", "{case}");
        }
    }
}

#[gpui::test]
fn terminal_priority_with_command_as_ctrl_sends_the_keys(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        set_command_key(&view, cx, true, true);
        received(&view, cx, &wire);
        press(cx, "cmd-0");
        assert_eq!(shown(&view, cx), 100);
        assert_ne!(received(&view, cx, &wire), "", "core={core}");
        press(cx, "cmd-=");
        press(cx, "cmd--");
        assert_eq!(shown(&view, cx), 100, "core={core}");

        // With Settings over the terminal its program gets no keys, so the
        // app takes them.
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
        });
        cx.run_until_parked();
        press(cx, "cmd-=");
        assert_eq!(shown(&view, cx), 110, "core={core}");
    }
}

/// Connects a Herdr 1 peer that can search.
fn find_peer(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> impl Sized + use<> {
    let (client, receipts) =
        crate::find::peer::connect().unwrap_or_else(|e| panic!("Find peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("zoom-find");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some() && this.terminal.live.connected
    }) {
        assert!(Instant::now() < deadline, "the Find peer has no surface");
        std::thread::sleep(Duration::from_millis(5));
    }
    receipts
}

#[gpui::test]
fn the_keys_work_over_every_sheet_and_without_focus(cx: &mut TestAppContext) {
    for place in ["settings", "hosts", "palette", "find", "nothing", "board"] {
        let (view, cx, _wire) = connected(cx, false);
        let _find = (place == "find").then(|| find_peer(&view, cx));
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                match place {
                    "settings" => this.begin_settings_modal(window, cx),
                    "hosts" => assert!(this.open_hosts(cx)),
                    "palette" => this
                        .toggle_palette(window, cx)
                        .unwrap_or_else(|e| panic!("palette: {e}")),
                    "find" => this.open_find(window, cx),
                    "board" => this.terminal.open = false,
                    _ => {}
                }
                cx.notify();
            });
            if matches!(place, "nothing" | "board") {
                window.blur(cx);
            }
        });
        cx.run_until_parked();
        let open = view.read_with(cx, |this, _| match place {
            "settings" => this.settings_modal,
            "hosts" => this.hosts_sheet_modal(),
            "palette" => this.actions.palette.is_open(),
            "find" => this.find.is_some(),
            _ => true,
        });
        assert!(open, "{place} did not open");
        press(cx, "cmd-+");
        assert_eq!(shown(&view, cx), 110, "{place}");
        press(cx, "cmd-0");
        assert_eq!(shown(&view, cx), 100, "{place}");
    }
}

#[gpui::test]
fn a_zoom_key_cancels_a_waiting_prefix(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    let prefix = view.update(cx, |this, _| {
        this.actions.herdr_prefix = true;
        this.actions
            .host_keys
            .prefix_keystroke(&this.terminal)
            .unwrap_or_else(|| panic!("no prefix"))
    });
    received(&view, cx, &wire);
    cx.update(|window, cx| window.dispatch_keystroke(prefix, cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.actions.host_keys.armed()));
    press(cx, "cmd-=");
    assert_eq!(shown(&view, cx), 110);
    assert!(!view.read_with(cx, |this, _| this.actions.host_keys.armed()));
    assert_eq!(received(&view, cx, &wire), "");
}

/// The key ends the composition, whose text arrives once, and changes the
/// size, on an iPad as on a Mac. Held down it goes on.
#[gpui::test]
fn a_zoom_key_ends_a_composition_and_changes_the_size(cx: &mut TestAppContext) {
    for on_mac in [false, true] {
        let (view, cx, wire) = connected(cx, false);
        view.update(cx, |this, _| this.on_mac = on_mac);
        received(&view, cx, &wire);
        view.update(cx, |this, cx| this.compose("か", cx));
        press(cx, "cmd-=");
        assert_eq!(shown(&view, cx), 110, "on a Mac: {on_mac}");
        assert_eq!(view.read_with(cx, |this, _| this.composed().len()), 0);
        assert_eq!(received(&view, cx, &wire), "か", "on a Mac: {on_mac}");
        cx.update(|window, cx| {
            let event = gpui::KeyDownEvent {
                keystroke: Keystroke::parse("cmd-=").unwrap_or_else(|e| panic!("{e}")),
                is_held: true,
                prefer_character_input: false,
            };
            window.dispatch_event(gpui::PlatformInput::KeyDown(event), cx);
        });
        crate::input_port::tests::support::repeat_counts(cx);
        assert_eq!(shown(&view, cx), 125, "on a Mac: {on_mac}");
    }
}

/// The sizes sent to a Herdr 1 peer since the last call.
fn resizes(wire: &Wire) -> usize {
    let Wire::Legacy(messages) = wire else {
        panic!("not a Herdr 1 peer")
    };
    messages
        .try_iter()
        .filter(|message| matches!(message, ClientMessage::ClientShellResize { .. }))
        .count()
}

#[gpui::test]
fn a_held_key_steps_slowly_and_sends_one_size(cx: &mut TestAppContext) {
    const REPEAT: Duration = Duration::from_millis(33);
    // Wide enough for two panes at 150%: a change to one pane would hold the
    // size until the peer has answered it.
    let screen = Screen::new(2000.0, 1400.0);
    let (view, cx, wire) = connected(cx, false);
    screen.frame(&view, cx);
    let size = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            this.terminal.size.map(|size| size.surface_size)
        })
    };
    let before = size(cx);
    assert!(before.is_some());
    std::thread::sleep(Duration::from_millis(50));
    resizes(&wire);

    let mut seen = Vec::new();
    for _ in 0..9 {
        cx.simulate_keystrokes("cmd-=");
        screen.frame(&view, cx);
        seen.push(shown(&view, cx));
        assert_eq!(size(cx), before, "a size was sent during the key repeat");
        cx.executor().advance_clock(REPEAT);
    }
    // A step at 0, 132 and 264 ms.
    assert_eq!(seen, [110, 110, 110, 110, 125, 125, 125, 125, 150]);

    cx.executor().advance_clock(RESIZE_HOLD);
    screen.frame(&view, cx);
    let after = size(cx);
    assert_ne!(after, before, "the new size was not sent");
    screen.frame(&view, cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut sent = 0;
    while sent == 0 {
        assert!(Instant::now() < deadline, "no size reached the peer");
        std::thread::sleep(Duration::from_millis(20));
        sent += resizes(&wire);
    }
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(sent + resizes(&wire), 1);
}

/// Full screen and split view on an iPad mini, 11-inch and 13-inch, and small
/// iPadOS windows.
const WINDOWS: [(f32, f32); 10] = [
    (1376.0, 1032.0),
    (1032.0, 1376.0),
    (1194.0, 834.0),
    (1133.0, 744.0),
    (744.0, 1133.0),
    (678.0, 1032.0),
    (561.0, 744.0),
    (507.0, 1024.0),
    (375.0, 744.0),
    (340.0, 520.0),
];

#[gpui::test]
fn every_step_leaves_a_terminal_in_every_window(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    for (width, height) in WINDOWS {
        let screen = Screen::new(width, height);
        for step in STEPS {
            choose(&view, cx, step);
            screen.frame(&view, cx);
            screen.frame(&view, cx);
            let first = shown(&view, cx);
            for _ in 0..3 {
                screen.frame(&view, cx);
                assert_eq!(shown(&view, cx), first, "{width}×{height} at {step}%");
            }
            view.read_with(cx, |this, _| {
                let scale = f32::from(first.max(100)) / 100.0;
                assert_eq!(this.text_scale.in_force, scale);
                assert!(first <= step);
                assert!(
                    this.shell.fit.too_small.is_none(),
                    "no terminal in {width}×{height} at {first}%"
                );
                assert_eq!(this.text_scale.chosen.percent(), step);
            });
        }
    }
}

#[gpui::test]
fn a_small_window_limits_the_size_and_keeps_the_choice(cx: &mut TestAppContext) {
    let large = Screen::new(1376.0, 1032.0);
    let small = Screen::new(507.0, 1024.0);
    let (view, cx, _wire) = connected(cx, false);
    choose(&view, cx, 200);
    large.frame(&view, cx);
    large.frame(&view, cx);
    assert_eq!(shown(&view, cx), 200);

    small.frame(&view, cx);
    small.frame(&view, cx);
    let limited = shown(&view, cx);
    assert!(limited < 200, "{limited}");
    // Larger than the limit changes nothing, the saved choice included.
    press(cx, "cmd-=");
    assert_eq!(shown(&view, cx), limited);
    let chosen =
        |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.text_scale.chosen.percent());
    assert_eq!(chosen(cx), 200);

    large.frame(&view, cx);
    large.frame(&view, cx);
    assert_eq!(shown(&view, cx), 200);

    // Smaller starts from what is shown.
    small.frame(&view, cx);
    small.frame(&view, cx);
    press(cx, "cmd--");
    assert!(shown(&view, cx) < limited);
    assert_eq!(chosen(cx), shown(&view, cx));
}

#[gpui::test]
fn a_window_too_small_at_a_larger_size_offers_100(cx: &mut TestAppContext) {
    let mut screen = Screen::new(1133.0, 744.0);
    let (view, cx, _wire) = connected(cx, false);
    choose(&view, cx, 200);
    screen.frame(&view, cx);
    screen.frame(&view, cx);
    screen.keyboard = 420.0;
    screen.frame(&view, cx);
    assert!(cx.debug_bounds("shell-too-small").is_some());
    let button = cx
        .debug_bounds("too-small-zoom-reset")
        .unwrap_or_else(|| panic!("no way back"));
    cx.simulate_click(button.center(), Default::default());
    screen.frame(&view, cx);
    screen.frame(&view, cx);
    assert_eq!(shown(&view, cx), 100);
    assert!(cx.debug_bounds("shell-too-small").is_none());

    // 100% makes no more room than 80%.
    let tiny = Screen::new(260.0, 300.0);
    for percent in [100, 80] {
        choose(&view, cx, percent);
        tiny.frame(&view, cx);
        assert!(cx.debug_bounds("shell-too-small").is_some());
        assert!(cx.debug_bounds("too-small-zoom-reset").is_none());
    }
}

#[gpui::test]
fn the_display_page_zooms_and_its_font_size_does_not_compound(cx: &mut TestAppContext) {
    let screen = Screen::new(1376.0, 1032.0);
    let (view, cx, _wire) = connected(cx, false);
    screen.frame(&view, cx);
    let font =
        |cx: &mut VisualTestContext| cx.update(|w, cx| view.read(cx).terminal_font_metrics(w).0);
    let base = font(cx);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/settings-tests")
        .join(format!("yebisu-zoom-display-{}", std::process::id()));
    view.update(cx, |this, _| {
        this.settings = Some(SettingsHost::open(root).unwrap_or_else(|e| panic!("settings: {e}")));
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < deadline, "settings did not load");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
    });
    let click = |cx: &mut VisualTestContext, name: &'static str| {
        screen.frame(&view, cx);
        let bounds = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is not painted"));
        cx.simulate_click(bounds.center(), Default::default());
        screen.frame(&view, cx);
    };
    for expected in [110, 125, 150] {
        click(cx, "settings-zoom-larger");
        assert_eq!(shown(&view, cx), expected);
    }
    assert_eq!(font(cx), base, "the zoom changed the font setting");
    click(cx, "font-plus");
    assert_eq!(font(cx), base + 1.0);
    click(cx, "settings-zoom-smaller");
    assert_eq!(shown(&view, cx), 125);
    click(cx, "settings-zoom-reset");
    assert_eq!(shown(&view, cx), 100);
    assert_eq!(font(cx), base + 1.0);

    // At 80% the terminal draws smaller, and the setting still moves by 1.
    click(cx, "settings-zoom-smaller");
    click(cx, "settings-zoom-smaller");
    assert_eq!(shown(&view, cx), 80);
    assert!((font(cx) - (base + 1.0) * 0.8).abs() < 0.001);
    click(cx, "font-plus");
    let setting = view.read_with(cx, |this, _| this.terminal.font.size);
    assert_eq!(setting, Some(base + 2.0));
}

#[gpui::test]
fn below_100_text_shrinks_and_boxes_keep_their_height(cx: &mut TestAppContext) {
    let screen = Screen::new(1376.0, 1032.0);
    let (view, cx, _wire) = connected(cx, false);
    let buttons = [
        "settings-zoom-smaller",
        "settings-zoom-reset",
        "settings-zoom-larger",
    ];
    let mut seen = Vec::new();
    for percent in [100, 80] {
        choose(&view, cx, percent);
        screen.frame(&view, cx);
        screen.frame(&view, cx);
        let grid = view.read_with(cx, |this, _| {
            assert_eq!(this.text_scale.in_force, 1.0);
            let size = this
                .terminal
                .size
                .unwrap_or_else(|| panic!("no terminal size"));
            size.surface_size
        });
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
        });
        screen.frame(&view, cx);
        let sizes = buttons.map(|name| {
            cx.debug_bounds(name)
                .unwrap_or_else(|| panic!("{name} is not painted"))
                .size
        });
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.end_settings_modal(window, cx));
        });
        seen.push((grid, sizes));
    }
    let [(full_grid, full), (small_grid, small)] = &seen[..] else {
        panic!("two sizes")
    };
    assert!(small_grid.cols > full_grid.cols && small_grid.rows > full_grid.rows);
    for ((name, full), small) in buttons.iter().zip(full).zip(small) {
        assert_eq!(small.height, full.height, "{name}");
        assert!(small.width < full.width, "{name} keeps its text size");
        assert!(small.width >= px(44.0), "{name} is hard to tap");
    }
}

#[gpui::test]
fn the_palette_and_the_shortcuts_list_name_the_keys(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    for prefix in [false, true] {
        view.update(cx, |this, _| {
            this.actions.herdr_prefix = prefix;
            let rows =
                crate::settings_pages::keyboard::shortcut_rows(&this.terminal, &this.actions);
            for (id, label, keys) in [
                ("increase_font_size", "Zoom In", vec!["⌘+", "⌘="]),
                ("decrease_font_size", "Zoom Out", vec!["⌘-"]),
                ("reset_font_size", "Zoom to 100%", vec!["⌘0"]),
            ] {
                let row = rows
                    .iter()
                    .find(|row| row.command_id == Some(id))
                    .unwrap_or_else(|| panic!("{id} is not listed"));
                assert_eq!(
                    (row.label.as_str(), &row.shortcuts),
                    (label, &keys.iter().map(ToString::to_string).collect())
                );
                assert!(row.available && row.shortcut_eligible, "{id}");
            }
        });
    }
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("Zoom In");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(shown(&view, cx), 110);
    assert!(!view.read_with(cx, |this, _| this.actions.palette.is_open()));
    assert!(
        crate::actions::catalog(
            &view.read_with(cx, |_, _| crate::terminal_view::TerminalView::default())
        )
        .iter()
        .filter(|row| Step::for_command(row.info.command).is_some())
        .all(|row| row.available && !crate::native_menus::in_os_menu(row))
    );
}

#[test]
fn only_command_with_a_zoom_key_is_a_step() {
    for (source, expected) in [
        ("cmd-=", Some(Step::Larger)),
        ("cmd-+", Some(Step::Larger)),
        ("cmd--", Some(Step::Smaller)),
        ("cmd-0", Some(Step::Reset)),
        ("cmd-_", None),
        ("cmd-alt-=", None),
        ("cmd-ctrl-0", None),
        ("ctrl-0", None),
        ("=", None),
        ("cmd-1", None),
    ] {
        let key = Keystroke::parse(source).unwrap_or_else(|e| panic!("{source}: {e}"));
        assert_eq!(Step::for_key(&key), expected, "{source}");
    }
    assert_eq!(Step::for_command(Command::Zoom), None);
}

/// The status bar and the keyboard keep their size on the screen.
#[test]
fn screen_lengths_are_compared_in_points() {
    let docked = |points: f32, scale: f32| {
        let ime = Edges {
            bottom: px(points / scale),
            ..Edges::default()
        };
        let window = layout::Size::new(1032.0 / scale, 1376.0 / scale);
        fit::software_keyboard_docked(window, &ime, scale)
    };
    for scale in TextScale::all().map(TextScale::window_factor) {
        assert!(docked(200.0, scale), "a software keyboard at {scale}");
        assert!(!docked(71.0, scale), "an input assistant at {scale}");
        let status = layout::top_band(32.0 / scale, true, scale);
        assert!((status.status_icons * scale - STATUS_ICONS_REACH).abs() < 0.01);
        let clear = layout::top_band(10.0 / scale, true, scale);
        assert_eq!(clear.status_icons, 0.0, "{scale}");
    }
}

//! T11: the card's placement, size, touch targets and QA wiring, and the
//! touch help line, through real GPUI layout.
use super::{
    changes_peer::{Options, Peer, spots},
    changes_scene::{LANDSCAPE, PORTRAIT, Report, fitted, install, press},
    core_open::at,
    gates::record,
    tap::{finger, received, target},
    touch::{activate, card, connected, hold, lift, opened, outside, show, tap_button, touch},
};
use crate::{
    app::Smoke,
    layout::TERMINAL_MIN_HEIGHT,
    settings::SettingsHost,
    shell::style::metric,
    terminal_links::{
        menu::{CARD_HEIGHT, CARD_WIDTH, card_origin, card_width},
        qa,
    },
};
use gpui::{
    Bounds, Entity, Pixels, Point, Size, TestAppContext, TouchPhase, VisualTestContext, point, px,
    size,
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

#[test]
fn the_card_goes_below_the_press_when_it_fits() {
    let canvas = bounds(100., 50., 800., 600.);
    let (x, y) = card_origin((400., 100.), 20., canvas, (CARD_WIDTH, CARD_HEIGHT));
    assert_eq!(y, 120., "below the pressed row");
    assert_eq!(x, 400. - CARD_WIDTH / 2.);
}

#[test]
fn the_card_goes_above_the_press_near_the_bottom() {
    let canvas = bounds(0., 0., 800., 600.);
    let (_, y) = card_origin((400., 560.), 20., canvas, (CARD_WIDTH, CARD_HEIGHT));
    assert_eq!(y, 560. - 20. - CARD_HEIGHT, "above the pressed row");
    assert!(y + CARD_HEIGHT <= 540., "its buttons lie over the finger");
}

#[test]
fn the_card_is_clamped_inside_the_terminal() {
    let canvas = bounds(10., 10., 400., 200.);
    for press in [(0., 0.), (400., 100.), (1000., 1000.)] {
        let width = card_width(400.);
        let (x, y) = card_origin(press, 20., canvas, (width, CARD_HEIGHT));
        assert!(x >= 10. + metric::SMALL_INSET, "{press:?}: left {x}");
        assert!(
            x + width <= 410. - metric::SMALL_INSET,
            "{press:?}: right {x}"
        );
        assert!(y >= 10. + metric::SMALL_INSET, "{press:?}: top {y}");
    }
    assert!(card_width(300.) <= 300. - 2. * metric::SMALL_INSET);
    assert!(card_width(100.) >= metric::TOUCH * 3., "three buttons fit");
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.run_until_parked();
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not drawn"))
}

/// The card inside the terminal canvas, three 44 pt buttons, no change to
/// the terminal's layout, and the target and label disclosed.
#[gpui::test]
fn t11_the_card_fits_the_terminal_and_reserves_no_layout(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let before = view.update(cx, |this, _| this.terminal.canvas_bounds);
    show(&view, cx, "osc8");
    let canvas = view
        .update(cx, |this, _| this.terminal.canvas_bounds)
        .unwrap_or_else(|| panic!("canvas"));
    assert_eq!(Some(canvas), before, "the card moved the terminal");
    let shown = drawn(cx, "url-card");
    assert!(
        canvas.contains(&shown.origin) && canvas.contains(&shown.bottom_right()),
        "card {shown:?} outside {canvas:?}"
    );
    for button in ["url-card-open", "url-card-copy-paste", "url-card-cancel"] {
        let b = drawn(cx, button);
        assert!(b.size.height >= px(metric::TOUCH), "{button} {b:?}");
        assert!(b.size.width >= px(metric::TOUCH), "{button} {b:?}");
    }
    drawn(cx, "url-card-target");
    drawn(cx, "url-card-label");
    // The press point is not under the Open button.
    let at = target(&view, cx, "osc8");
    assert!(
        !drawn(cx, "url-card-open").contains(&at),
        "Open under the finger"
    );
}

/// A narrow, short terminal keeps the card and its buttons inside.
#[gpui::test]
fn t11_a_narrow_terminal_keeps_the_card_inside(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.simulate_resize(size(px(520.), px(700.)));
    cx.run_until_parked();
    let at = target(&view, cx, "plain");
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_some(), "no card");
    let canvas = view
        .update(cx, |this, _| this.terminal.canvas_bounds)
        .unwrap_or_else(|| panic!("canvas"));
    for element in ["url-card", "url-card-open", "url-card-cancel"] {
        let b = drawn(cx, element);
        assert!(
            canvas.contains(&b.origin) && b.right() <= canvas.right(),
            "{element} {b:?} outside {canvas:?}"
        );
    }
    tap_button(cx, "url-card-cancel");
}

/// The Command Palette names the touch gesture without a keyboard.
#[gpui::test]
fn t11_the_help_line_shows_without_a_hardware_keyboard(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.shell.fit.hardware_keyboard = false;
            assert!(this.toggle_palette(window, cx).is_ok());
        });
    });
    drawn(cx, "palette-touch-hint");
}

/// The card's buttons and what a tap on each does.
const BUTTONS: [(&str, &str); 3] = [
    ("url-card-cancel", "cancel"),
    ("url-card-copy-paste", "menu"),
    ("url-card-open", "open"),
];

/// A terminal on a links peer that answers every resize, in a window of
/// `window`, whose taps are told apart by what they did.
struct Buttons<'a> {
    view: Entity<Smoke>,
    cx: &'a mut VisualTestContext,
    peer: Peer,
    presented: Rc<dyn Fn() -> usize>,
    report: Report,
}

impl<'a> Buttons<'a> {
    fn new(cx: &'a mut TestAppContext, window: Size<Pixels>, osc8: &str) -> Self {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(window);
        activate(&view, cx);
        let options = Options {
            resizes: true,
            panes: true,
            osc8: osc8.into(),
            ..Options::default()
        };
        let peer = install(&view, cx, "a", options);
        let calls = record(&view, cx);
        Self {
            view,
            cx,
            peer,
            presented: Rc::new(move || calls.borrow().presented.len()),
            report: Report::default(),
        }
    }

    fn resize(&mut self, window: Size<Pixels>) {
        self.cx.simulate_resize(window);
        self.cx.run_until_parked();
        fitted(&self.view, self.cx);
    }

    fn canvas(&mut self) -> Bounds<Pixels> {
        let canvas = self
            .view
            .read_with(self.cx, |this, _| this.terminal.canvas_bounds);
        canvas.unwrap_or_else(|| panic!("no terminal drawn"))
    }

    /// The window point of the explicit hyperlink at `spot`.
    fn spot(&mut self, spot: &str) -> Point<Pixels> {
        let frame = self.view.read_with(self.cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref();
            surface.map(|surface| (surface.frame.width, surface.frame.height))
        });
        let frame = frame.unwrap_or_else(|| panic!("no frame"));
        let cell = spots(frame).into_iter().find(|(name, _)| *name == spot);
        let (_, cell) = cell.unwrap_or_else(|| panic!("no {spot}"));
        at(&self.view, self.cx, cell)
    }

    /// A card on the explicit hyperlink, which has a label, or on the refused
    /// `mailto:` address.
    fn link(&mut self, name: &str) -> Point<Pixels> {
        match name {
            "mailto" => at(&self.view, self.cx, (3, 2)),
            _ => self.spot("top left"),
        }
    }

    fn show(&mut self, at: Point<Pixels>) {
        press(&self.view, self.cx, "button test", at);
    }

    fn cancel(&mut self) {
        tap_button(self.cx, "url-card-cancel");
    }

    /// Every button is at least 44 x 44 pt (the literal number of the check),
    /// whole inside the card, the terminal and the window, and clear of the
    /// other two.
    fn sized(&mut self, item: &str, row: &str) {
        let canvas = self.canvas();
        let window = self.cx.update(|window, _| window.viewport_size());
        let window = Bounds::new(point(px(0.), px(0.)), window);
        let shown = drawn(self.cx, "url-card");
        let buttons = BUTTONS.map(|(name, _)| (name, drawn(self.cx, name)));
        for (index, (name, b)) in buttons.iter().enumerate() {
            let large = b.size.width >= px(44.) && b.size.height >= px(44.);
            self.report
                .check(item, row, large, &format!("{name} is {:?}", b.size));
            for (what, around) in [("card", shown), ("terminal", canvas), ("window", window)] {
                self.report.check(
                    item,
                    row,
                    b.is_contained_within(&around),
                    &format!("{name} {b:?} leaves the {what} {around:?}"),
                );
            }
            for (other, o) in &buttons[index + 1..] {
                let apart = !b.intersects(o);
                self.report
                    .check(item, row, apart, &format!("{name} lies over {other}"));
            }
        }
    }

    /// What a finger tap at `at` did with the card shown.
    fn tapped(&mut self, at: Point<Pixels>) -> String {
        let before = (opened(&self.view, self.cx), (self.presented)());
        finger(self.cx, at);
        let after = (opened(&self.view, self.cx), (self.presented)());
        let gone = card(&self.view, self.cx).is_none();
        match (after.0 - before.0, after.1 - before.1, gone) {
            (0, 0, false) => "nothing".into(),
            (0, 0, true) => "cancel".into(),
            (0, 1, true) => "menu".into(),
            (1, 0, true) => "open".into(),
            other => format!("{other:?}"),
        }
    }

    /// A fresh card for every tap: 1 pt inside the middle of each edge of a
    /// button runs that button's action, 1 pt outside runs none.
    fn edges(&mut self, item: &str, row: &str, prepare: impl Fn(&mut Self)) {
        for (name, action) in BUTTONS {
            for edge in ["left", "right", "top", "bottom"] {
                for (off, expected) in [(-1., action), (1., "nothing")] {
                    prepare(self);
                    let b = drawn(self.cx, name);
                    let (middle, off) = (b.center(), px(off));
                    let at = match edge {
                        "left" => point(b.left() - off, middle.y),
                        "right" => point(b.right() + off, middle.y),
                        "top" => point(middle.x, b.top() - off),
                        _ => point(middle.x, b.bottom() + off),
                    };
                    let did = self.tapped(at);
                    self.report.check(
                        item,
                        row,
                        did == expected,
                        &format!("{name}, {off:?} past its {edge} edge: {did}, not {expected}"),
                    );
                    if card(&self.view, self.cx).is_some() {
                        self.cancel();
                    }
                }
            }
        }
    }

    /// Each button of a fresh card does its work once, for a link at every
    /// edge of the terminal: the card lies whole inside the terminal, off the
    /// pressed row, and Open hands over exactly `url`.
    fn reach(&mut self, item: &str, row: &str, url: &str, prepare: impl Fn(&mut Self)) {
        for (spot, _) in spots((80, 24)) {
            for (name, action) in BUTTONS {
                let row = format!("{row}, {spot}");
                let pressed = self.spot(spot);
                self.show(pressed);
                prepare(self);
                let (canvas, shown) = (self.canvas(), drawn(self.cx, "url-card"));
                self.report.check(
                    item,
                    &row,
                    shown.is_contained_within(&canvas),
                    &format!("the card {shown:?} leaves the terminal {canvas:?}"),
                );
                let clear = shown.top() > pressed.y || shown.bottom() < pressed.y;
                self.report
                    .check(item, &row, clear, "the card covers the pressed row");
                let at = drawn(self.cx, name).center();
                let did = self.tapped(at);
                self.report
                    .check(item, &row, did == action, &format!("{name}: {did}"));
                if action == "open" {
                    let handed = self.cx.opened_url();
                    self.report.check(
                        item,
                        &row,
                        handed.as_deref() == Some(url),
                        &format!("opened {handed:?}"),
                    );
                }
                if card(&self.view, self.cx).is_some() {
                    self.cancel();
                }
            }
        }
    }

    /// Compact, chosen as the owner does: Settings, Font, Compact, Done.
    fn compact(&mut self, test: &str) {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("card-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
        let host = SettingsHost::open(root).unwrap_or_else(|e| panic!("{e}"));
        self.view.update(self.cx, |this, _| {
            this.settings = Some(host);
            this.settings_fonts = vec!["SauceCodePro Nerd Font Mono".into()];
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.view.update(self.cx, |this, cx| {
            this.poll_settings(cx);
            this.settings.as_ref().is_some_and(SettingsHost::ready)
        }) {
            assert!(Instant::now() < deadline, "settings not ready");
            std::thread::sleep(Duration::from_millis(2));
        }
        fitted(&self.view, self.cx);
        let before = self.cell_height();
        for control in ["shell-footer-settings", "density-Compact", "settings-close"] {
            tap_button(self.cx, control);
        }
        fitted(&self.view, self.cx);
        let after = self.cell_height();
        assert!(after < before, "Compact kept the {before} pt row: {after}");
    }

    fn cell_height(&mut self) -> f32 {
        self.view
            .read_with(self.cx, |this, _| this.terminal.geometry.cell_height)
    }

    /// Drags a finger up inside the destination until its end shows, calling
    /// `during` with the finger still down.
    fn scroll_target(&mut self, mut during: impl FnMut(&mut Self)) {
        let area = drawn(self.cx, "url-card-target");
        let before = drawn(self.cx, "url-card-target-text");
        assert!(
            before.bottom() > area.bottom(),
            "the destination fits: {before:?} in {area:?}"
        );
        let from = point(area.center().x, area.bottom() - px(4.));
        // Each drag goes up to the top of the window.
        let step = point(px(0.), (from.y - px(4.)) / 4.);
        for _ in 0..8 {
            if drawn(self.cx, "url-card-target-text").bottom() <= area.bottom() + px(1.) {
                break;
            }
            touch(self.cx, TouchPhase::Started, from);
            for steps in 1..=4 {
                touch(self.cx, TouchPhase::Moved, from - step * steps as f32);
            }
            during(self);
            // Resting before the lift, the finger leaves no fling behind: a
            // tap that catches one stops it and presses nothing.
            std::thread::sleep(Duration::from_millis(60));
            touch(self.cx, TouchPhase::Ended, from - step * 4.);
            self.cx.run_until_parked();
        }
        let after = drawn(self.cx, "url-card-target-text");
        assert!(after.top() < before.top(), "the text did not move");
        assert!(
            after.bottom() <= area.bottom() + px(1.),
            "the end of the destination never showed: {after:?} in {area:?}"
        );
    }
}

const STANDARD: Size<Pixels> = size(px(1200.), px(1000.));

/// An address of 1,500 characters.
fn long_url() -> String {
    let mut url = String::from("https://example.com/l66/long/");
    while url.len() < 1500 {
        url.push_str(&format!("{:04}/", url.len()));
    }
    url.truncate(1500);
    url
}

/// D6: the size of the buttons in every window a Split View or a turn gives,
/// in both densities and with a long destination, and the area of each that
/// answers: exactly the one drawn.
#[gpui::test]
fn every_card_button_is_44_points_and_answers_exactly_where_it_is_drawn(cx: &mut TestAppContext) {
    let mut test = Buttons::new(cx, STANDARD, qa::OSC8);
    for (width, height) in [(375., 1032.), (507., 1024.), (561., 744.), (678., 1032.)] {
        test.resize(size(px(width), px(height)));
        for name in ["osc8", "mailto"] {
            let link = test.link(name);
            test.show(link);
            test.sized("D6.5", &format!("{width} x {height}, {name}"));
            test.cancel();
        }
    }
    test.resize(LANDSCAPE);
    for (window, turn) in [(PORTRAIT, "to portrait"), (LANDSCAPE, "and back")] {
        test.resize(window);
        for name in ["osc8", "mailto"] {
            let link = test.link(name);
            test.show(link);
            test.sized("D6.8", &format!("{turn}, {name}"));
            test.cancel();
        }
    }
    let fresh = |test: &mut Buttons| {
        let link = test.link("osc8");
        test.show(link);
    };
    test.resize(STANDARD);
    for name in ["osc8", "mailto"] {
        let link = test.link(name);
        test.show(link);
        test.sized("D6.11", &format!("Standard, {name}"));
        test.cancel();
    }
    test.edges("D6.12", "Standard", fresh);
    test.compact("edges");
    for name in ["osc8", "mailto"] {
        let link = test.link(name);
        test.show(link);
        test.sized("D6.14", &format!("Compact, {name}"));
        test.cancel();
    }
    test.edges("D6.15", "Compact", fresh);
    test.report.done();
}

/// D6: the same with a destination of 1,500 characters, before, while and
/// after a finger scrolls it.
#[gpui::test]
fn every_card_button_keeps_its_size_and_place_under_a_long_destination(cx: &mut TestAppContext) {
    let mut test = Buttons::new(cx, STANDARD, &long_url());
    let link = test.link("osc8");
    test.show(link);
    test.sized("D6.17", "before the scroll");
    test.scroll_target(|test| test.sized("D6.17", "while a finger scrolls"));
    test.sized("D6.17", "after the scroll");
    // Held again without closing the card, the link's new card starts at the
    // beginning of the address, where its host is.
    test.show(link);
    let area = drawn(test.cx, "url-card-target");
    let text = drawn(test.cx, "url-card-target-text");
    assert_eq!(text.top(), area.top(), "the new card starts scrolled");
    test.cancel();
    test.edges("D6.18", "scrolled to the end", |test| {
        test.show(link);
        test.scroll_target(|_| {});
    });
    test.report.done();
}

/// D6: a terminal as low as the app draws one, down to its minimum height.
#[gpui::test]
fn every_card_button_is_44_points_in_the_lowest_terminal(cx: &mut TestAppContext) {
    let mut test = Buttons::new(cx, STANDARD, qa::OSC8);
    let mut windows = vec![(340., 520.), (375., 744.), (507., 1024.), (561., 744.)];
    // The windows that leave the terminal exactly its minimum, narrow and
    // wide: what lies above and below it keeps its height.
    for width in [340., 1200.] {
        test.resize(size(px(width), px(520.)));
        let height = f32::from(test.canvas().size.height);
        windows.push((width, 520. - (height - TERMINAL_MIN_HEIGHT)));
    }
    for (index, (width, height)) in windows.into_iter().enumerate() {
        test.resize(size(px(width), px(height)));
        if index >= 4 {
            let canvas = test.canvas();
            assert_eq!(canvas.size.height, px(TERMINAL_MIN_HEIGHT), "{width}");
            let small = test.cx.debug_bounds("shell-too-small");
            assert!(small.is_none(), "{width}: no terminal is drawn");
        }
        for name in ["osc8", "mailto"] {
            let link = test.link(name);
            test.show(link);
            test.sized("D6.2", &format!("{width} x {height}, {name}"));
            test.cancel();
        }
    }
    test.report.done();
}

/// D6: every button of a card at any edge of the terminal can be reached and
/// does its work, after each turn, in Compact density and under a destination
/// scrolled to its end.
#[gpui::test]
fn every_card_button_can_be_reached_and_works(cx: &mut TestAppContext) {
    let mut test = Buttons::new(cx, LANDSCAPE, qa::OSC8);
    test.resize(PORTRAIT);
    test.reach("D6.7", "turned to portrait", qa::OSC8, |_| {});
    test.resize(LANDSCAPE);
    test.reach("D6.7", "turned back", qa::OSC8, |_| {});
    test.resize(STANDARD);
    test.reach("D6.10", "Standard", qa::OSC8, |_| {});
    test.compact("reach");
    test.reach("D6.13", "Compact", qa::OSC8, |_| {});
    test.report.done();
    let url = long_url();
    let mut test = Buttons::new(cx, STANDARD, &url);
    // The control: the same swipe on the terminal itself reaches the host.
    let from = test.spot("middle");
    touch(test.cx, TouchPhase::Started, from);
    for step in 1..=4 {
        let to = from + point(px(0.), px(20. * step as f32));
        touch(test.cx, TouchPhase::Moved, to);
    }
    std::thread::sleep(Duration::from_millis(60));
    touch(test.cx, TouchPhase::Ended, from + point(px(0.), px(80.)));
    let swiped = received(&test.view, test.cx, &test.peer.wire);
    assert_ne!(swiped, [], "a swipe on the terminal scrolls it");
    // `received` made the terminal forget the size it asked for.
    activate(&test.view, test.cx);
    fitted(&test.view, test.cx);
    // Before any scroll, and said at once: under a text that pushes them out
    // of a card at the bottom, the buttons would leave the window.
    let link = test.spot("bottom left");
    test.show(link);
    test.sized("D6.16", "before the scroll, bottom left");
    std::mem::take(&mut test.report).done();
    test.cancel();
    test.reach("D6.16", "scrolled to the end", &url, |test| {
        let before = BUTTONS.map(|(name, _)| drawn(test.cx, name));
        test.scroll_target(|_| {});
        let after = BUTTONS.map(|(name, _)| drawn(test.cx, name));
        test.report.check(
            "D6.16",
            "scrolled to the end",
            before == after,
            "scrolling the destination moved a button",
        );
    });
    let input = received(&test.view, test.cx, &test.peer.wire);
    assert_eq!(input, [], "the terminal behind the card got input");
    test.report.done();
}

/// GPUI's double tap: the second finger lifts at most this long after the
/// first, by the real clock.
const DOUBLE_TAP: Duration = Duration::from_millis(400);

/// Two quick taps where `layer` is, the first of which closes it. `false`
/// when this machine was too slow for a double tap, which tests nothing.
fn second_tap_is_dropped(cx: &mut TestAppContext, layer: &str) -> bool {
    let (view, cx, wire) = connected(cx);
    let at = match layer {
        "the menu's backdrop" => {
            tap_button(cx, "shell-more");
            drawn(cx, "shell-overflow-backdrop").center()
        }
        _ => {
            show(&view, cx, "plain");
            match layer {
                "Open" => drawn(cx, "url-card-open").center(),
                "Cancel" => drawn(cx, "url-card-cancel").center(),
                _ => outside(&view, cx),
            }
        }
    };
    let first = Instant::now();
    finger(cx, at);
    assert!(card(&view, cx).is_none(), "{layer}: the card stayed");
    assert!(cx.debug_bounds("shell-overflow-menu").is_none(), "{layer}");
    finger(cx, at);
    if first.elapsed() > DOUBLE_TAP {
        return false;
    }
    assert_eq!(opened(&view, cx), u64::from(layer == "Open"), "{layer}");
    view.update(cx, |this, _| {
        assert!(this.handoff.selection.is_none(), "{layer}: selected");
        assert!(!this.handoff.passive_highlight, "{layer}: highlighted");
        assert!(!this.handoff.blocks_input(), "{layer}: typing is blocked");
    });
    cx.simulate_input("x");
    let typed = received(&view, cx, &wire);
    assert_eq!(typed.len(), 1, "{layer}: typed once, got {typed:?}");
    // A double tap that is the terminal's own still selects.
    std::thread::sleep(DOUBLE_TAP + Duration::from_millis(10));
    let first = Instant::now();
    finger(cx, at);
    finger(cx, at);
    if first.elapsed() > DOUBLE_TAP {
        return false;
    }
    let selecting = view.update(cx, |this, _| this.handoff.blocks_input());
    assert!(selecting, "{layer}: the terminal's own double tap");
    true
}

/// d21: the second of two quick taps on a layer that the first one closed is
/// not the terminal's: it selects nothing, asks for no keyboard and leaves
/// typing as it was.
#[gpui::test]
fn a_second_quick_tap_on_open_reaches_nothing_behind(cx: &mut TestAppContext) {
    for layer in ["Open", "Cancel", "outside the card", "the menu's backdrop"] {
        let quick = (0..20).any(|_| second_tap_is_dropped(cx, layer));
        assert!(quick, "{layer}: no double tap in 20 tries");
    }
}

use super::*;
use crate::{
    layout::Size,
    mock_peer,
    shell::{add_host::SheetMode, fit},
    terminal::InputTarget,
};
use gpui::{
    AnyWindowHandle, App, ClipboardItem, Edges, EntityInputHandler, Global, TestAppContext,
    VisualTestContext, WindowInsets, size,
};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientMessage, ClientPaneInputEvent};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Dismissals(std::cell::RefCell<Vec<AnyWindowHandle>>);

impl Global for Dismissals {}

// GPUI's test platform keeps its dismissal counter private to the crate.
pub(super) fn observe_dismissal(dismiss: fn(&Window), cx: &App) -> impl FnOnce(&Window) + '_ {
    move |window| {
        dismiss(window);
        if let Some(dismissals) = cx.try_global::<Dismissals>() {
            dismissals.0.borrow_mut().push(window.window_handle());
        }
    }
}

pub(super) fn record_dismissals(cx: &mut VisualTestContext) -> AnyWindowHandle {
    cx.update(|window, app| {
        app.set_global(Dismissals::default());
        window.window_handle()
    })
}

pub(super) fn assert_dismissals(cx: &mut VisualTestContext, expected: &[AnyWindowHandle]) {
    cx.update(|_, app| assert_eq!(app.global::<Dismissals>().0.borrow().as_slice(), expected));
}

fn destination() -> Destination {
    Destination {
        generation: 1,
        epoch: 0,
        boot: "boot".into(),
        target: InputTarget::Pane("w1:p1".into()),
    }
}

fn commit(text: &str) -> GeneratedInput {
    GeneratedInput {
        destination: destination(),
        event: ClientPaneInputEvent::TextCommit(text.into()),
    }
}

fn down(code: ClientKeyCode, modifiers: u8) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code,
        modifiers,
        kind: ClientKeyKind::Press,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    }
}

#[test]
fn latch_applies_to_one_scalar_and_emits_a_balanced_report_all_pair() {
    let mut state = State::default();
    for action in [Action::Control, Action::Alt] {
        state.toggle(action, destination());
        assert!(state.pressed(action, Some(&destination())));
    }
    assert_eq!(
        apply_latch(&mut state, commit("かな"), true),
        [Some(commit("かな")), None]
    );
    assert!(state.is_armed());
    let [Some(press), Some(release)] = apply_latch(&mut state, commit("a"), true) else {
        panic!("both keyboard events should reach the same destination");
    };
    for (event, expected_kind) in [
        (press, ClientKeyKind::Press),
        (release, ClientKeyKind::Release),
    ] {
        assert!(matches!(event.event, ClientPaneInputEvent::Key {
            code: ClientKeyCode::Char('a'), modifiers: 6, kind, tracks_release: true, ..
        } if kind == expected_kind));
        assert_eq!(event.destination, destination());
    }
    assert!(!state.is_armed());
    assert_eq!(
        apply_latch(&mut state, commit("b"), false),
        [Some(commit("b")), None]
    );
}

#[test]
fn toggling_twice_and_switching_destination_both_clear_the_latch() {
    let mut state = State::default();
    state.toggle(Action::Alt, destination());
    state.toggle(Action::Alt, destination());
    assert!(!state.is_armed());
    let mut other = destination();
    other.epoch += 1;
    state.toggle(Action::Control, other);
    assert_eq!(
        apply_latch(&mut state, commit("x"), false),
        [Some(commit("x")), None]
    );
    assert!(!state.is_armed());
}

#[test]
fn a_committed_control_character_consumes_the_latch_without_reencoding() {
    for (modifier, text) in [(Action::Control, "\n"), (Action::Alt, "\t")] {
        let mut state = State::default();
        state.toggle(modifier, destination());
        assert_eq!(
            apply_latch(&mut state, commit(text), true),
            [Some(commit(text)), None]
        );
        assert_eq!(
            apply_latch(&mut state, commit("a"), true),
            [Some(commit("a")), None]
        );
        assert!(!state.is_armed());
    }
}

fn insets(keyboard: f32, left: f32) -> WindowInsets {
    WindowInsets {
        ime: Edges {
            bottom: px(keyboard),
            left: px(left),
            ..Edges::default()
        },
        ..WindowInsets::default()
    }
}

#[test]
fn keys_show_on_the_bar_or_the_band_by_keyboard_state() {
    use bar::{Placement as P, Surface as S, surface};
    // (placement, docked inset, hardware, native field) -> surface. Every
    // software keyboard has its keys on itself (#276 layout D): the row or
    // the bar, a floating one included.
    for (placement, docked, hardware, native, expected) in [
        (P::Docked, true, false, false, S::Bar),
        (P::Undocked, false, false, false, S::Bar),
        (P::Floating, false, false, false, S::Bar),
        // The inset can be up before the first frame notification is read.
        (P::Hidden, true, false, false, S::Bar),
        (P::Hidden, false, false, false, S::None),
        // A hardware keyboard alone shows nothing in any state.
        (P::Docked, true, true, false, S::None),
        (P::Floating, false, true, false, S::None),
        (P::Hidden, false, true, false, S::None),
        // A native field owns the keyboard (and has its own bar).
        (P::Docked, true, false, true, S::None),
        (P::Floating, false, false, true, S::None),
    ] {
        assert_eq!(
            surface(placement, docked, hardware, native),
            expected,
            "{placement:?} docked={docked} hardware={hardware} native={native}"
        );
    }
}

/// #276 layout D (owner 2026-11-29): the accessory row, except a docked
/// keyboard in a window under 800 pt tall gets the narrowed bar; a hidden
/// keyboard keeps the last layout; a hardware keyboard alone gets neither.
#[test]
fn a_docked_keyboard_in_a_short_window_gets_the_bar_and_every_other_the_row() {
    use bar::{Layout as L, Placement as P, layout};
    const MINI_LANDSCAPE: f32 = 756.;
    const MINI_PORTRAIT: f32 = 1158.;
    const ELEVEN_LANDSCAPE: f32 = 834.;
    // (placement, docked inset, height, previous, hardware) -> layout
    for (placement, docked, height, previous, hardware, expected) in [
        (P::Docked, true, MINI_LANDSCAPE, None, false, Some(L::Bar)),
        (P::Docked, true, 744., Some(L::Row), false, Some(L::Bar)),
        (P::Docked, true, 799.5, None, false, Some(L::Bar)),
        (P::Docked, true, 800., None, false, Some(L::Row)),
        (P::Docked, true, MINI_PORTRAIT, None, false, Some(L::Row)),
        (P::Docked, true, ELEVEN_LANDSCAPE, None, false, Some(L::Row)),
        // Floating, split or moved up: the row, also in a short window.
        (
            P::Floating,
            false,
            MINI_LANDSCAPE,
            Some(L::Bar),
            false,
            Some(L::Row),
        ),
        (
            P::Undocked,
            false,
            MINI_LANDSCAPE,
            Some(L::Bar),
            false,
            Some(L::Row),
        ),
        (
            P::Undocked,
            true,
            MINI_LANDSCAPE,
            Some(L::Bar),
            false,
            Some(L::Row),
        ),
        // A docked keyboard whose inset is still animating up from zero:
        // the placement decides, so no row comes and goes meanwhile.
        (
            P::Docked,
            false,
            MINI_LANDSCAPE,
            Some(L::Row),
            false,
            Some(L::Bar),
        ),
        (P::Docked, false, MINI_LANDSCAPE, None, false, Some(L::Bar)),
        // No keyboard yet: the inset decides, else the last layout stays.
        (
            P::Hidden,
            true,
            MINI_LANDSCAPE,
            Some(L::Row),
            false,
            Some(L::Bar),
        ),
        (
            P::Hidden,
            false,
            MINI_LANDSCAPE,
            Some(L::Row),
            false,
            Some(L::Row),
        ),
        (P::Hidden, false, MINI_LANDSCAPE, None, false, Some(L::Bar)),
        (
            P::Hidden,
            false,
            MINI_PORTRAIT,
            Some(L::Bar),
            false,
            Some(L::Row),
        ),
        // A hardware keyboard alone.
        (P::Docked, true, MINI_LANDSCAPE, Some(L::Bar), true, None),
        (P::Hidden, false, MINI_PORTRAIT, Some(L::Row), true, None),
    ] {
        assert_eq!(
            layout(placement, docked, height, previous, hardware),
            expected,
            "{placement:?} docked={docked} {height} after {previous:?} hardware={hardware}"
        );
    }
}

#[test]
fn only_a_full_width_docked_software_keyboard_counts_as_docked() {
    let window = Size::new(1376., 1032.);
    for (height, left, expected) in [
        (498., 0., true),
        (498., 420., false),
        (71., 0., false),
        (25., 0., false),
        (0., 0., false),
    ] {
        assert_eq!(
            fit::software_keyboard_docked(window, &insets(height, left).ime, 1.0),
            expected,
            "{height} {left}"
        );
    }
}

/// An item's name: a key's, `arrows` or `more`.
fn item_name(item: &bar::Item) -> &str {
    match item {
        bar::Item::Key(button) => &button.name,
        bar::Item::Arrows(_) => keys::ARROWS_NAME,
        bar::Item::More => keys::MORE_NAME,
    }
}

fn menu_names(model: &bar::Model) -> Vec<&str> {
    model.menu.iter().map(|button| &*button.name).collect()
}

/// The keys of a build without a key bar file.
fn today(layout: Option<bar::Layout>, latch: Modifiers) -> bar::Model {
    bar::model(&Default::default(), layout, latch)
}

/// #276 layout D: the row is ctrl alt esc tab ` ^ \ [ ] < >, the arrow key,
/// ⌘ ⋯ and Hide; the bar is ctrl ⌥ ⎋ ⇥ | the arrow key, ⌘ and … with the
/// symbols at the top of its menu. Every key is somewhere on each, once, and
/// each id finds its key again.
#[test]
fn the_bar_is_blink_with_alt_and_a_menu() {
    let row = today(Some(bar::Layout::Row), Modifiers::default());
    assert_eq!(row.layout, Some(bar::Layout::Row));
    assert!(row.leading.is_empty() && row.trailing.is_empty());
    let names: Vec<_> = row.row.iter().map(item_name).collect();
    assert_eq!(
        names,
        [
            "ctrl",
            "alt",
            "esc",
            "tab",
            "backtick",
            "caret",
            "backslash",
            "bracket-left",
            "bracket-right",
            "less",
            "greater",
            "arrows",
            "cmd",
            "more",
            "hide"
        ]
    );
    assert_eq!(
        menu_names(&row),
        ["paste", "prefix", "pipe", "tilde", "slash", "minus"]
    );

    let narrow = today(Some(bar::Layout::Bar), Modifiers::default());
    assert_eq!(narrow.layout, Some(bar::Layout::Bar));
    assert!(narrow.row.is_empty());
    fn groups(groups: &[Vec<bar::Item>]) -> Vec<Vec<&str>> {
        groups
            .iter()
            .map(|group| group.iter().map(item_name).collect())
            .collect()
    }
    assert_eq!(groups(&narrow.leading), [vec!["ctrl", "alt", "esc", "tab"]]);
    assert_eq!(
        groups(&narrow.trailing),
        [vec!["arrows"], vec!["cmd"], vec!["more"]]
    );
    assert_eq!(narrow.items().count(), 7);
    assert_eq!(
        menu_names(&narrow),
        [
            "backtick",
            "caret",
            "backslash",
            "bracket-left",
            "bracket-right",
            "less",
            "greater",
            "paste",
            "prefix",
            "pipe",
            "tilde",
            "slash",
            "minus",
            "hide"
        ]
    );

    for model in [row, narrow] {
        let mut all: Vec<&bar::Button> = Vec::new();
        for item in model.items() {
            match item {
                bar::Item::Key(button) => all.push(button),
                bar::Item::Arrows(arrows) => {
                    let names: Vec<_> = arrows.iter().map(|button| &*button.name).collect();
                    assert_eq!(names, ["up", "down", "left", "right"]);
                    all.extend(arrows.iter());
                }
                bar::Item::More => all.extend(&model.menu),
            }
        }
        assert_eq!(all.len(), keys::ALL.len(), "{:?}", model.layout);
        for button in all {
            assert_eq!(
                keys::by_id(button.id).map(|key| (key.name, key.action)),
                Some((&*button.name, button.action))
            );
            assert!(!button.selected);
        }
    }
    // ctrl is the word on every surface, so it never reads as ^.
    assert_eq!(keys::ALL[0].symbol, None);
    assert_eq!(keys::ALL[0].label, "ctrl");
}

#[test]
fn the_bar_draws_the_latch_and_is_empty_for_a_hardware_keyboard() {
    let latch = Modifiers {
        control: true,
        platform: true,
        ..Modifiers::default()
    };
    for layout in [bar::Layout::Row, bar::Layout::Bar] {
        let model = today(Some(layout), latch);
        assert_eq!(model.selected(), ["ctrl", "cmd"], "{layout:?}");
    }
    assert_eq!(today(None, latch), bar::Model::default());
}

/// A short window's switch from the bar to the row waits `ROW_SETTLE` for
/// its placement to stay (turning an iPad mini passes a moment of
/// Floating); every other switch is at once.
#[test]
fn the_switch_from_the_bar_to_the_row_waits_for_the_placement_to_settle() {
    use bar::{Layout as L, ROW_SETTLE, settle};
    let start = Instant::now();
    let later = |ms: u64| start + Duration::from_millis(ms);
    // Bar to row: shown later, once the placement stayed.
    assert_eq!(
        settle(Some(L::Bar), Some(L::Row), None, start),
        (Some(L::Bar), Some(start))
    );
    assert_eq!(
        settle(Some(L::Bar), Some(L::Row), Some(start), later(100)),
        (Some(L::Bar), Some(start))
    );
    let due = start + ROW_SETTLE;
    assert_eq!(
        settle(Some(L::Bar), Some(L::Row), Some(start), due),
        (Some(L::Row), None)
    );
    // The moment passed: the bar again, and the wait is forgotten.
    assert_eq!(
        settle(Some(L::Bar), Some(L::Bar), Some(start), later(100)),
        (Some(L::Bar), None)
    );
    // Every other switch at once.
    assert_eq!(
        settle(Some(L::Row), Some(L::Bar), None, start),
        (Some(L::Bar), None)
    );
    assert_eq!(
        settle(None, Some(L::Row), None, start),
        (Some(L::Row), None)
    );
    assert_eq!(settle(Some(L::Bar), None, Some(start), start), (None, None));
}

/// Presses the row's (or the bar's) key `name` as herdr-uikit's press
/// stream does.
pub(crate) fn press_row_key(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext, name: &str) {
    let id = keys::id_of(name).unwrap_or_else(|| panic!("no key {name}"));
    view.update_in(cx, |app, window, cx| app.press_bar_key(id, window, cx));
    cx.run_until_parked();
}

pub(super) fn install(app: &mut Smoke, client: sheprd_client::Client) {
    app.select_host("key-band-peer");
    let generation = app.terminal.link.reset();
    app.terminal.link.install(generation, Ok(client));
    app.terminal.open = true;
}

/// Returns once the view has painted a frame of the size it last asked for.
/// The inbox can be ahead of the view: input ready by the inbox alone turns
/// unready at the next paint, which syncs it with the view's older frame, and
/// stays so until a poll, which the test clock never fires.
pub(crate) fn wait_for_terminal(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    // Only a window on its way needs it: a held key counts the clock.
    if view.read_with(cx, |app, _| app.shell.settle.holds()) {
        crate::terminal_view::settle::settled(cx);
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        view.update(cx, |app, cx| {
            app.poll_terminal(cx);
            cx.notify();
        });
        cx.run_until_parked();
        if view.read_with(cx, |app, _| {
            app.terminal.input.ready && !app.row_tabs().is_empty()
        }) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "private peer did not become ready"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A narrow window zooms the first of the tab's two panes. This peer's answer
/// has a frame of its own size, and no key is sent before the next one of the
/// window's size, which never comes. Call it before the window gets narrow.
pub(super) fn never_zoom(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |app, _| {
        let live = &mut app.terminal.link.inbox.lock();
        let live = live.as_mut().unwrap_or_else(|error| panic!("{error}"));
        for live in [&mut **live, &mut app.terminal.live] {
            live.methods.retain(|method| method != "pane.zoom");
        }
    });
}

/// A software keyboard docked `height` points tall (none at 0), or a
/// hardware keyboard's bar when `attached`.
pub(crate) fn set_insets(
    view: &gpui::Entity<Smoke>,
    cx: &mut VisualTestContext,
    height: f32,
    attached: bool,
) {
    view.update(cx, |app, cx| {
        app.shell.fit.insets = Some(insets(height, 0.));
        app.shell.fit.hardware_keyboard_attached = attached;
        app.shell.fit.keyboard_placement = if height > 0. {
            bar::Placement::Docked
        } else {
            bar::Placement::Hidden
        };
        cx.notify();
    });
    cx.run_until_parked();
}

/// The accessory row's height, the bottom inset herdr-uikit gives a window
/// whose row sits at the screen's bottom below a floating keyboard.
pub(crate) const ROW_INSET: f32 = 48.;

/// A floating software keyboard: its keys on the accessory row at the
/// window's bottom, which takes `ROW_INSET`.
pub(crate) fn float_keyboard(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| {
        app.shell.fit.insets = Some(insets(ROW_INSET, 0.));
        app.shell.fit.hardware_keyboard_attached = false;
        app.shell.fit.keyboard_placement = bar::Placement::Floating;
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_docked_keyboard_gets_the_pager_band_and_a_floating_one_the_keys(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, _) = mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    for (width, height, keyboard) in [(1376., 1032., 498.), (1210., 834., 320.)] {
        cx.simulate_resize(size(px(width), px(height)));
        wait_for_terminal(&view, cx);
        set_insets(&view, cx, 0., false);
        wait_for_terminal(&view, cx);
        let bare_size = view
            .update(cx, |app, _| app.terminal.size)
            .unwrap_or_else(|| panic!("size before keyboard"))
            .surface_size;
        let starting = cx
            .debug_bounds("shell-terminal")
            .unwrap_or_else(|| panic!("terminal"));
        assert!(cx.debug_bounds("shell-key-band").is_none());
        assert!(cx.debug_bounds("shell-status-shortcuts").is_some());

        // Docked: the keys are on the keyboard's accessory row (a window
        // this tall); above the keyboard only the thin pager band, and one
        // pane shows at a time.
        set_insets(&view, cx, keyboard, false);
        wait_for_terminal(&view, cx);
        assert!(
            cx.debug_bounds("shell-key-band").is_none(),
            "docked key band"
        );
        let pager = cx
            .debug_bounds("shell-pager-band")
            .unwrap_or_else(|| panic!("missing pager band"));
        assert_eq!(pager.size, size(px(width), px(PAGER_HEIGHT)));
        assert_eq!(pager.bottom(), px(height - keyboard));
        assert!(cx.debug_bounds("shell-status-software-keyboard").is_some());
        assert!(cx.debug_bounds("shell-status-shortcuts").is_none());
        let model = view.read_with(cx, |app, _| app.keyboard_bar_model().cloned());
        assert_eq!(
            model.as_ref().and_then(|model| model.layout),
            Some(bar::Layout::Row)
        );
        assert_eq!(model.map(|model| model.row.len()), Some(15));
        let terminal = cx
            .debug_bounds("shell-terminal")
            .unwrap_or_else(|| panic!("terminal"));
        assert_eq!(
            starting.size.height - terminal.size.height,
            px(keyboard + PAGER_HEIGHT)
        );
        assert!(view.update_in(cx, |app, window, _| app.pager_available_at(window)));
        view.update(cx, |app, _| {
            let layout = app.layout_for(
                Size::new(width, height),
                &insets(keyboard, 0.),
                Default::default(),
                false,
            );
            assert_eq!(
                layout.key_band,
                Some(crate::layout::Rect::new(
                    0.,
                    height - keyboard - PAGER_HEIGHT,
                    width,
                    PAGER_HEIGHT
                ))
            );
            assert_eq!(layout.status_bar.bottom(), height - keyboard - PAGER_HEIGHT);
        });

        // Floating (#276 layout D): the keys are on the accessory row, which
        // UIKit puts at the screen's bottom; it takes its height as the
        // bottom inset, so the status bar and the terminal end above it and
        // the terminal keeps its width. No in-app band.
        float_keyboard(&view, cx);
        wait_for_terminal(&view, cx);
        assert!(cx.debug_bounds("shell-pager-band").is_none());
        assert!(cx.debug_bounds("shell-key-band").is_none(), "floating band");
        // A floating keyboard limits no space: every pane shows, as before.
        assert!(!view.update_in(cx, |app, window, _| app.pager_available_at(window)));
        let model = view.read_with(cx, |app, _| app.keyboard_bar_model().cloned());
        assert_eq!(
            model.as_ref().and_then(|model| model.layout),
            Some(bar::Layout::Row)
        );
        assert_eq!(model.map(|model| model.row.len()), Some(15));
        let terminal = cx
            .debug_bounds("shell-terminal")
            .unwrap_or_else(|| panic!("terminal"));
        let status = view.update_in(cx, |app, window, _| app.frame_layout(window).status_bar);
        assert!(
            status.bottom() <= height - ROW_INSET,
            "status bar under the row"
        );
        assert!(
            terminal.bottom() <= px(status.y),
            "terminal under the status bar"
        );
        assert_eq!(terminal.size.width, starting.size.width);
        assert_eq!(starting.size.height - terminal.size.height, px(ROW_INSET));
        let with_row = view
            .update(cx, |app, _| app.terminal.size)
            .unwrap_or_else(|| panic!("size with the row"))
            .surface_size;
        assert_eq!(with_row.cols, bare_size.cols);
        assert!(with_row.rows < bare_size.rows);
        assert!(cx.debug_bounds("shell-status-software-keyboard").is_some());

        // A hardware keyboard alone: no band, no row or bar keys.
        set_insets(&view, cx, keyboard, true);
        assert!(cx.debug_bounds("shell-key-band").is_none());
        assert!(cx.debug_bounds("shell-pager-band").is_none());
        assert_eq!(
            view.read_with(cx, |app, _| app.keyboard_bar_model().cloned()),
            Some(bar::Model::default())
        );
        set_insets(&view, cx, 71., false);
        assert!(cx.debug_bounds("shell-key-band").is_none());
    }
}

fn tap(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is absent"));
    cx.simulate_click(bounds.center(), Modifiers::default());
}

pub(crate) fn received(replies: &std::sync::mpsc::Receiver<ClientMessage>) -> ClientPaneInputEvent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let incoming = replies.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        match incoming {
            Ok(ClientMessage::ClientShellPaneInput { events, .. }) => {
                assert_eq!(events.len(), 1);
                return events
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| panic!("empty input"));
            }
            Ok(_) => continue,
            Err(error) => panic!("peer did not receive the key: {error}"),
        }
    }
}

/// The keys' presses (the accessory row's, as herdr-uikit's stream delivers
/// them, with the arrow key's four ids) reach the current peer as semantic
/// input, and the latches apply.
#[gpui::test]
fn taps_use_semantic_input_on_the_current_peer(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let (client, replies) =
        mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    float_keyboard(&view, cx);
    wait_for_terminal(&view, cx);
    cx.update(|window, app| {
        view.update(app, |view, cx| view.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
    for (name, code) in [("esc", ClientKeyCode::Esc), ("tab", ClientKeyCode::Tab)] {
        press_row_key(&view, cx, name);
        assert_eq!(received(&replies), down(code, 0), "{name}");
    }
    // The arrow key's ids, as the row's model gives them.
    let arrows = view.read_with(cx, |app, _| {
        app.keyboard_bar_model().and_then(|model| {
            model.items().find_map(|item| match item {
                bar::Item::Arrows(arrows) => Some(arrows.each_ref().map(|button| button.id)),
                _ => None,
            })
        })
    });
    let Some(arrows) = arrows else {
        panic!("the row has no arrow key");
    };
    for (id, code) in arrows.into_iter().zip([
        ClientKeyCode::Up,
        ClientKeyCode::Down,
        ClientKeyCode::Left,
        ClientKeyCode::Right,
    ]) {
        view.update_in(cx, |app, window, cx| app.press_bar_key(id, window, cx));
        cx.run_until_parked();
        assert_eq!(received(&replies), down(code, 0), "arrow {id}");
    }
    for (name, text) in [
        ("pipe", "|"),
        ("tilde", "~"),
        ("slash", "/"),
        ("minus", "-"),
    ] {
        press_row_key(&view, cx, name);
        assert_eq!(received(&replies), commit(text).event, "{name}");
    }
    press_row_key(&view, cx, "ctrl");
    press_row_key(&view, cx, "alt");
    press_row_key(&view, cx, "slash");
    assert_eq!(received(&replies), down(ClientKeyCode::Char('/'), 6));
    press_row_key(&view, cx, "minus");
    assert_eq!(received(&replies), commit("-").event);

    press_row_key(&view, cx, "ctrl");
    cx.simulate_input("c");
    assert_eq!(received(&replies), down(ClientKeyCode::Char('c'), 2));
    cx.simulate_input("a");
    assert_eq!(received(&replies), commit("a").event);

    press_row_key(&view, cx, "ctrl");
    cx.update(|window, app| {
        view.update(app, |app, cx| {
            app.replace_text_in_range(None, "\n", window, cx);
        });
    });
    assert_eq!(received(&replies), commit("\n").event);
    cx.simulate_input("a");
    assert_eq!(received(&replies), commit("a").event);

    cx.write_to_clipboard(ClipboardItem::new_string("key band paste".into()));
    press_row_key(&view, cx, "paste");
    cx.run_until_parked();
    assert_eq!(
        received(&replies),
        ClientPaneInputEvent::Paste("key band paste".into())
    );

    press_row_key(&view, cx, "alt");
    assert!(view.update(cx, |app, _| app.shell.frame.key_band.is_armed()));
    let window = record_dismissals(cx);
    press_row_key(&view, cx, "hide");
    assert_dismissals(cx, &[window]);
    assert!(!view.update(cx, |app, _| app.shell.frame.key_band.is_armed()));
}

#[gpui::test]
fn hide_dismisses_the_keyboard_over_settings(cx: &mut TestAppContext) {
    hide_over_sheet(cx, "settings-overlay", |app, window, cx| {
        app.begin_settings_modal(window, cx);
    });
}

#[gpui::test]
fn hide_dismisses_the_keyboard_over_add_host(cx: &mut TestAppContext) {
    hide_over_sheet(cx, "hosts-overlay", |app, window, cx| {
        app.open_hosts(cx);
        app.shell.hosts_sheet.open_add(SheetMode::Add, "");
        app.hand_keys_to_sheet(window, cx);
    });
}

/// The compact row's Hide (the GPUI row a compact window draws; regular
/// windows have the keys on UIKit's row, above every sheet) is drawn over a
/// sheet's scrim and dismisses the keyboard, while the other keys wait.
fn hide_over_sheet(
    cx: &mut TestAppContext,
    overlay: &'static str,
    open: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>),
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(320.), px(834.)));
    let (client, _) = mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    let window = record_dismissals(cx);
    float_keyboard(&view, cx);
    // Scroll the overflowing row to its end, where Hide is.
    let row = cx
        .debug_bounds("key-band-esc")
        .unwrap_or_else(|| panic!("the compact row is absent"));
    swipe(cx, row.center(), -2000., 0.);
    cx.update(|window, app| view.update(app, |app, cx| open(app, window, cx)));
    cx.run_until_parked();
    let scrim = cx
        .debug_bounds(overlay)
        .unwrap_or_else(|| panic!("{overlay} is absent"));
    let hide = cx
        .debug_bounds("key-band-hide")
        .unwrap_or_else(|| panic!("Hide is absent"));
    assert!(scrim.contains(&hide.center()));
    cx.update(|window, app| {
        view.update(app, |app, cx| {
            assert!(app.input_modal());
            app.shell
                .frame
                .key_band
                .toggle(Action::Control, destination());
            app.press_key_band(Action::Key("tab"), window, cx);
            assert!(app.shell.frame.key_band.is_armed());
            app.press_key_band(Action::Paste, window, cx);
            assert!(app.shell.frame.key_band.is_armed());
        });
    });
    assert_dismissals(cx, &[]);
    tap(cx, "key-band-hide");
    assert_dismissals(cx, &[window]);
    view.update(cx, |app, _| {
        assert!(app.input_modal());
        assert!(!app.shell.frame.key_band.is_armed());
    });
}

/// One finger pan step of `x`, `y` points over `at` (issue #137 PR 2).
fn swipe(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, x: f32, y: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(x), px(y))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Started,
        source: gpui::ScrollSource::Touch,
    });
    cx.run_until_parked();
}

/// Issue #137 PR 2: the overflowing key band moves sideways under a
/// sideways swipe only; a vertical swipe leaves it where it is.
#[gpui::test]
fn the_key_band_ignores_vertical_swipes(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(320.), px(834.)));
    let (client, _) = mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    float_keyboard(&view, cx);
    wait_for_terminal(&view, cx);
    let esc = |cx: &mut VisualTestContext| {
        cx.debug_bounds("key-band-esc")
            .unwrap_or_else(|| panic!("esc key"))
    };
    let at = esc(cx).center();
    let start = esc(cx).left();
    swipe(cx, at, 0., -80.);
    assert_eq!(esc(cx).left(), start, "a vertical swipe moved the band");
    swipe(cx, at, -80., 0.);
    assert!(
        esc(cx).left() < start,
        "a sideways swipe must move the overflowing band"
    );
}

/// While the native search panel is up (issue #138), a band press that began
/// on the old layout changes nothing: Hide dismisses no keyboard and keeps
/// the latch, and a key sends no input.
#[gpui::test]
fn band_presses_while_search_is_open_change_nothing(cx: &mut TestAppContext) {
    use crate::shell::search::{SearchEvent, tests::fake::RecordedSearch};
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let (client, replies) =
        mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    wait_for_terminal(&view, cx);
    float_keyboard(&view, cx);
    cx.update(|window, app| {
        view.update(app, |view, cx| view.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
    let fake = RecordedSearch::default();
    let presenter = fake.clone();
    view.update(cx, |app, _| {
        app.shell.search.set_presenter(Box::new(presenter))
    });
    record_dismissals(cx);
    cx.update(|window, app| {
        view.update(app, |app, cx| {
            let anchor = app.search_anchor(point(px(1.), px(1.)));
            app.open_sidebar_search(anchor, window, cx);
        });
    });
    fake.push(SearchEvent::Opened);
    cx.run_until_parked();
    assert!(
        view.update(cx, |app, _| app.search_open()),
        "fixture: the search panel is up"
    );
    cx.update(|window, app| {
        view.update(app, |app, cx| {
            app.shell
                .frame
                .key_band
                .toggle(Action::Control, destination());
            app.press_key_band(Action::Hide, window, cx);
            assert!(
                app.shell.frame.key_band.is_armed(),
                "Hide acted while the panel was up"
            );
            app.press_key_band(Action::Key("escape"), window, cx);
        });
    });
    cx.run_until_parked();
    assert_dismissals(cx, &[]);
    let deadline = Instant::now() + Duration::from_millis(300);
    while let Ok(message) = replies.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        assert!(
            !matches!(message, ClientMessage::ClientShellPaneInput { .. }),
            "a band key reached the terminal while the panel was up: {message:?}"
        );
    }
}

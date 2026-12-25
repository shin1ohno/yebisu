//! The pane map sheet with real touches: every pane live at its place, a tap
//! goes there, and looking neither resizes nor types anywhere.
use super::*;
use crate::{
    core::{
        Command, Session,
        status::{PollPlan, StatusSource},
    },
    core_mock::Host,
    shell::{
        search::tests::{requests, sent},
        single_pane::Mailbox,
    },
};
use gpui::{Entity, TouchEvent, TouchId, TouchPhase, VisualTestContext};
use sheet::Shown;
use std::time::Duration;

const MAP: &str = "shell-tab-map-0";

/// One finger down and up at the middle of `selector`.
pub(super) fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
        .center();
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(9),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

pub(super) fn draw(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.poll_pane_map(cx);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

pub(super) fn focused(this: &Smoke) -> Option<String> {
    crate::board::snapshot(&this.terminal.live)?
        .focused_pane_id
        .clone()
}

fn run(view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command) {
    view.update(cx, |this, _| {
        this.try_core_command(command)
            .unwrap_or_else(|e| panic!("command: {e}"));
    });
}

/// A Herdr 2 host whose first tab is a split of `t1` and the pane it spawned,
/// and whose second tab holds `t2`; the first tab is on the screen. Returns
/// the id of the spawned pane.
pub(super) fn herdr2<'a>(
    cx: &'a mut TestAppContext,
    host: &Host,
    width: f32,
) -> (Entity<Smoke>, String, &'a mut VisualTestContext) {
    let (backend, _wire) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(1000.)));
    cx.update(|window, _| window.activate_window());
    view.update(cx, |this, _| {
        this.select_host("pro-dev");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = crate::live::Live::default();
        this.terminal.open = true;
        let session = Session::start_with(
            "pro-dev".into(),
            generation,
            this.terminal.link.inbox.clone(),
            move || Ok(backend),
            None,
            Mailbox::detached(),
            PollPlan {
                source: StatusSource::Core,
                period: Duration::from_millis(20),
            },
        );
        this.terminal.core = Some(session.unwrap_or_else(|e| panic!("session: {e}")));
    });
    wait(&view, cx, "the Herdr 2 session", |this| {
        this.terminal.live.connected
    });
    let first = view
        .read_with(cx, |this, _| focused(this))
        .unwrap_or_else(|| panic!("a first pane"));
    let other = if first == "t2" { "t1" } else { "t2" };
    run(&view, cx, Command::Split);
    wait(&view, cx, "the split", |this| {
        focused(this).is_some_and(|pane| pane != first)
    });
    let spawned = view
        .read_with(cx, |this, _| focused(this))
        .unwrap_or_else(|| panic!("the new pane"));
    run(&view, cx, Command::FocusAddress(other.into()));
    wait(&view, cx, "the second tab", |this| {
        focused(this).as_deref() == Some(other)
    });
    run(&view, cx, Command::FocusAddress(first.clone()));
    wait(&view, cx, "the first tab", |this| {
        focused(this) == Some(first.clone())
            && this.core_tabs().first().is_some_and(|tab| tab.active)
    });
    draw(&view, cx);
    (view, spawned, cx)
}

/// Waits until the host has the last size of both drawn panes: the split and
/// the way back to the first tab each send their own.
fn sized(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &Host, panes: [&str; 2]) {
    wait(view, cx, "the sizes of the split", |this| {
        let Some(whole) = this.terminal.size.map(|options| options.surface_size) else {
            return false;
        };
        let viewers = host.viewers();
        let (attaches, resizes) = (viewers.attaches(), viewers.resizes());
        let sizes = panes.map(|pane| {
            let own = attaches.iter().rev().find(|own| own.terminal == pane)?;
            let last = resizes.iter().rev().find(|(at, _)| *at == own.channel);
            Some(last.map_or(own.size, |(_, size)| *size))
        });
        let [Some(left), Some(right)] = sizes else {
            return false;
        };
        // The line between them takes one column, and an odd one stays free.
        (1..=2).contains(&whole.cols.saturating_sub(left.0 + right.0))
            && [left.1, right.1] == [whole.rows; 2]
    });
}

/// (a) of the design. The map of the tab on the screen shows both panes live
/// without an attach or a resize, and a tap on the second one goes there.
#[gpui::test]
fn a_tap_on_the_tabs_map_shows_its_panes_and_a_tap_on_one_goes_there(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, second, cx) = herdr2(cx, &host, 1200.);
    let first = view.read_with(cx, |this, _| focused(this));
    let first = first.unwrap_or_else(|| panic!("a first pane"));
    sized(&view, cx, &host, [&first, &second]);
    let before = (
        host.viewers().attaches().len(),
        host.viewers().resizes().len(),
    );
    tap(cx, MAP);
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    draw(&view, cx);
    wait(&view, cx, "the live screens", |this| {
        this.terminal
            .core
            .as_ref()
            .is_some_and(|core| core.previews().latest().screens.len() == 2)
    });
    draw(&view, cx);
    let place = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is not painted"))
    };
    let (left, right) = (place(cx, "pane-map-pane-1"), place(cx, "pane-map-pane-2"));
    assert!(left.right() < right.left(), "side by side as on the screen");
    assert!(left.size.height > px(200.), "drawn large: {left:?}");
    assert_eq!(
        (
            host.viewers().attaches().len(),
            host.viewers().resizes().len()
        ),
        before,
        "the map of the drawn tab attaches and resizes nothing"
    );
    tap(cx, "pane-map-pane-2");
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
    wait(&view, cx, "the second pane", |this| {
        focused(this).as_deref() == Some(second.as_str())
    });
}

/// Another tab's panes are watched by observers, and never resized.
#[gpui::test]
fn another_tabs_panes_are_watched_without_a_resize(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, second, cx) = herdr2(cx, &host, 1200.);
    let first = view.read_with(cx, |this, _| focused(this));
    let first = first.unwrap_or_else(|| panic!("a first pane"));
    sized(&view, cx, &host, [&first, &second]);
    let before = host.viewers().attaches().len();
    let resizes = host.viewers().resizes().len();
    tap(cx, MAP);
    tap(cx, "pane-map-tab-1");
    draw(&view, cx);
    wait(&view, cx, "the other tab's screen", |this| {
        this.terminal
            .core
            .as_ref()
            .is_some_and(|core| !core.previews().latest().screens.is_empty())
    });
    let attaches = host.viewers().attaches().split_off(before);
    assert!(!attaches.is_empty());
    assert!(attaches.iter().all(|viewer| viewer.observe), "{attaches:?}");
    assert_eq!(host.viewers().resizes().len(), resizes);
    // Its pane opens the tab.
    tap(cx, "pane-map-pane-1");
    wait(&view, cx, "the second tab", |this| {
        this.core_tabs().get(1).is_some_and(|tab| tab.active)
    });
    // Closed, the sheet watches nothing any more.
    wait(&view, cx, "the detach", |_| {
        attaches
            .iter()
            .all(|viewer| host.viewers().detached(viewer.channel))
    });
}

/// (e) of the design: the panes were another connection's.
#[gpui::test]
fn a_tap_after_a_reconnect_is_refused(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _, cx) = herdr2(cx, &host, 1200.);
    let before = view.read_with(cx, |this, _| focused(this));
    tap(cx, MAP);
    assert!(cx.debug_bounds("pane-map-pane-2").is_some());
    view.update(cx, |this, _| this.terminal.link.generation += 1);
    tap(cx, "pane-map-pane-2");
    view.update(cx, |this, _| this.terminal.link.generation -= 1);
    assert!(
        view.read_with(cx, |this, _| this.terminal.live.status.clone())
            .contains("Stale")
    );
    draw(&view, cx);
    assert_eq!(view.read_with(cx, |this, _| focused(this)), before);
}

/// The second tap of a double tap renames the tab, as before the map.
#[gpui::test]
fn a_double_tap_on_the_map_still_renames(cx: &mut TestAppContext) {
    use crate::shell::rename::tests::{double_click, install_fake};
    let (view, _receipts, cx) = terminal(cx);
    let field = install_fake(&view, cx);
    draw(&view, cx);
    double_click(cx, MAP);
    draw(&view, cx);
    assert!(
        !view.read_with(cx, |this, _| this.pane_map_open()),
        "the map closed for the rename"
    );
    assert_eq!(field.presents(), 1, "the rename field opened");
}

/// Herdr 1: the map is drawn from the frame on the screen, and a tap sends
/// one focus request for that pane.
#[gpui::test]
fn a_herdr1_pane_is_focused_from_the_map(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    draw(&view, cx);
    requests(&receipts);
    tap(cx, MAP);
    let pane = view
        .read_with(cx, |this, _| focused(this))
        .unwrap_or_else(|| panic!("focused"));
    view.update(cx, |this, cx| {
        assert!(matches!(
            this.shell.pane_map.open.as_ref().map(|open| &open.shown),
            Some(Shown::Tab(_))
        ));
        cx.notify();
    });
    tap(cx, "pane-map-pane-1");
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
    let asked = requests(&receipts);
    assert_eq!(
        asked
            .iter()
            .filter(|request| request.contains("pane.focus") && request.contains(&pane))
            .count(),
        1,
        "{asked:?}"
    );
}

/// While the sheet is open no key reaches the terminal; Escape closes it.
#[gpui::test]
fn the_terminal_gets_no_key_while_the_map_is_open(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    draw(&view, cx);
    sent(&view, &receipts, cx);
    cx.simulate_keystrokes("cmd-shift-m");
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    cx.simulate_keystrokes("a b");
    assert!(sent(&view, &receipts, cx).is_empty());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
    cx.simulate_keystrokes("x");
    assert!(!sent(&view, &receipts, cx).is_empty(), "the keys are back");
}

/// In a narrow window the pager's row stays while the map is open: without
/// it the terminal would grow and be resized just by looking.
#[gpui::test]
fn opening_the_map_in_a_narrow_window_resizes_nothing(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _, cx) = herdr2(cx, &host, 340.);
    for _ in 0..5 {
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    let before = host.viewers().resizes().len();
    tap(cx, "shell-compact-map");
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    for _ in 0..5 {
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(host.viewers().resizes().len(), before);
    tap(cx, "pane-map-close");
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
}

/// The menu's row opens the same sheet.
#[gpui::test]
fn the_menu_opens_the_map(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    tap(cx, "shell-more");
    tap(cx, "shell-overflow-item-Show all panes");
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
}

/// A terminal in no tab is looked at first: observer only, and nothing is
/// opened until "Open as tab".
#[gpui::test]
fn a_helper_in_no_tab_is_peeked_before_it_is_opened(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, spawned, cx) = herdr2(cx, &host, 1200.);
    // A terminal another client runs.
    let mut live = view.read_with(cx, |this, _| {
        this.core_tabs()
            .into_iter()
            .flat_map(|tab| tab.panes)
            .collect::<Vec<_>>()
    });
    assert!(live.contains(&spawned));
    live.push("t50".into());
    host.set_live(&live.iter().map(String::as_str).collect::<Vec<_>>());
    let before = host.viewers().attaches().len();
    let tabs = view.read_with(cx, |this, _| this.core_tabs().len());
    let opened =
        cx.update(|window, cx| view.update(cx, |this, cx| this.peek_terminal("t50", window, cx)));
    assert!(opened);
    draw(&view, cx);
    wait(&view, cx, "the peek", |this| {
        this.terminal
            .core
            .as_ref()
            .is_some_and(|core| core.previews().latest().screens.contains_key("t50"))
    });
    let attaches = host.viewers().attaches().split_off(before);
    assert!(attaches.iter().all(|viewer| viewer.observe), "{attaches:?}");
    assert_eq!(
        view.read_with(cx, |this, _| this.core_tabs().len()),
        tabs,
        "looking opens no tab"
    );
    tap(cx, "pane-map-open-tab");
    wait(&view, cx, "its tab", |this| {
        focused(this).as_deref() == Some("t50") && this.core_tabs().len() == tabs + 1
    });
}

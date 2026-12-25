//! A refused publication: the last scene stays, one line says why, and the
//! next good publication clears it.
use super::*;
use crate::{
    diagnostics::tests::recorded,
    mod_view::{Error, Scene},
    shell::style::text,
};
use yebisu_mod_wire::Component;

fn install(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    result: crate::mod_view::Result<Scene>,
) {
    view.update(cx, |this, _| this.install_mod_scene(result));
    redraw(view, cx);
}

fn notice(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    let words = view.update(cx, |this, _| this.shell.mod_view.notice());
    let line = cx.debug_bounds("shell-mod-error");
    assert_eq!(words.is_some(), line.is_some(), "{words:?} at {line:?}");
    if let Some(line) = line {
        let dock = cx
            .debug_bounds("shell-mod-dock")
            .unwrap_or_else(|| panic!("a notice without its region"));
        assert_eq!(line, line.intersect(&dock));
        // One line of 12 pt text and its insets.
        assert!(
            (20.0..44.0).contains(&f32::from(line.size.height)),
            "{line:?}"
        );
        // The words on the line are the notice's own: the test platform's
        // glyphs are all 0.6 em wide.
        let drawn = cx
            .debug_bounds("shell-mod-error-words")
            .unwrap_or_else(|| panic!("a notice without words"));
        let count = words.as_deref().unwrap_or_default().chars().count();
        let expected = count as f32 * 0.6 * text::SECONDARY;
        let width = f32::from(drawn.size.width);
        assert!((width - expected).abs() < 1., "{words:?} is {width} wide");
        assert_eq!(drawn, drawn.intersect(&line));
    }
    words
}

/// Taps +1 where the counter draws it, and returns the events.
fn tap_plus(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(usize, EventKind)> {
    let plus = cx
        .debug_bounds("mod-node-3")
        .unwrap_or_else(|| panic!("+1 not painted"));
    cx.simulate_click(plus.center(), Modifiers::none());
    cx.run_until_parked();
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let events = events.iter().map(|e| (e.target, e.kind));
    // The region was away while the line was down (#1155).
    events
        .filter(|(_, kind)| !matches!(kind, EventKind::Visible(_)))
        .collect()
}

#[gpui::test]
fn issue_2112_a_refused_method_keeps_the_panel_and_names_the_method(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install(&view, cx, Fixture::Counter.adopt());
    let (dock, plus) = (
        cx.debug_bounds("shell-mod-dock"),
        cx.debug_bounds("mod-node-3"),
    );
    assert!(dock.is_some() && plus.is_some());
    install(&view, cx, Err(Error::UnsupportedOp("group".into())));
    assert_eq!(cx.debug_bounds("shell-mod-dock"), dock);
    assert_eq!(cx.debug_bounds("mod-node-3"), plus, "the last scene moved");
    let words = notice(&view, cx).unwrap_or_default();
    assert!(words.contains("group"), "{words}");
    assert_eq!(tap_plus(&view, cx), []);
}

#[gpui::test]
fn issue_1643_the_last_view_stays_until_the_next_good_one(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install(&view, cx, Fixture::Counter.adopt());
    assert_eq!(notice(&view, cx), None);
    let refused = Error::UnsupportedComponent(Component::Progress);
    install(&view, cx, Err(refused));
    assert!(cx.debug_bounds("mod-node-0").is_some());
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("fixture: Progress is not supported yet")
    );
    assert_eq!(tap_plus(&view, cx), []);
    install(&view, cx, Fixture::Counter.adopt());
    assert_eq!(notice(&view, cx), None);
    assert_eq!(tap_plus(&view, cx), [(3, EventKind::Click)]);
}

#[gpui::test]
fn issue_639_a_mod_that_never_drew_says_why_and_is_logged_once(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let codes = recorded(|| {
        for _ in 0..2 {
            view.update(cx, |this, cx| this.load_mod_fixture("missing".into(), cx));
            cx.run_until_parked();
            redraw(&view, cx);
        }
    });
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("fixture: unknown mod fixture missing")
    );
    assert!(cx.debug_bounds("mod-node-0").is_none());
    let refusals = codes.iter().filter(|code| code.starts_with("mod_"));
    assert_eq!(refusals.collect::<Vec<_>>(), [&"mod_refused_fixture"]);
}

#[gpui::test]
fn issue_1020_a_mod_that_failed_once_comes_back_in_the_same_window(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let load = |name: &str, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| this.load_mod_fixture(name.into(), cx));
        cx.run_until_parked();
        redraw(&view, cx);
    };
    load("missing", cx);
    assert!(notice(&view, cx).is_some());
    load("counter", cx);
    assert_eq!(notice(&view, cx), None);
    let (region, error) = view.update(cx, |this, _| {
        (
            this.shell.fit.mod_regions.m2,
            this.shell.mod_view.error.clone(),
        )
    });
    assert_eq!((region, error), (ModSlot::Wants(M2_RANGE.default), None));
    assert!(cx.debug_bounds("shell-mod-dock").is_some());
    assert_eq!(tap_plus(&view, cx), [(3, EventKind::Click)]);
}

#[gpui::test]
fn issue_930_a_mods_list_draws_its_rows_in_the_dock(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install(&view, cx, Fixture::List.adopt());
    assert_eq!(notice(&view, cx), None);
    let dock = cx.debug_bounds("shell-mod-dock");
    assert!(dock.is_some());
    assert_eq!(cx.debug_bounds("mod-node-1"), dock);
    let row = cx
        .debug_bounds("mod-node-2")
        .unwrap_or_else(|| panic!("no row painted"));
    assert_eq!(row.size.height, px(24.));
}

#[gpui::test]
fn issue_1156_the_last_view_is_there_after_ten_locked_minutes(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    install(&view, cx, Fixture::Counter.adopt());
    let revision = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let scene = this.shell.mod_view.scene.as_ref();
            scene.map(|scene| (scene.generation, scene.pub_rev))
        })
    };
    let before = revision(&view, cx);
    assert!(before.is_some());
    view.update(cx, |this, _| this.suspend_links());
    redraw(&view, cx);
    assert!(view.update(cx, |this, _| this.shell.mod_view.faded));
    assert_eq!(tap_plus(&view, cx), []);
    let locked = Duration::from_secs(600);
    view.update(cx, |this, _| this.shell.fit.clock_ahead = locked);
    cx.executor().advance_clock(locked);
    cx.run_until_parked();
    let (client, _receipts) = mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| this.terminal.reconnect.suspended = false);
    connect(&view, client, cx);
    // The status bar hands the line state to the clock in one frame, and the
    // region is laid out with it in the next.
    redraw(&view, cx);
    redraw(&view, cx);
    assert!(cx.debug_bounds("shell-mod-dock").is_some());
    assert_eq!(notice(&view, cx), None);
    assert_eq!(revision(&view, cx), before);
    let (error, faded) = view.update(cx, |this, _| {
        let state = &this.shell.mod_view;
        (state.error.clone(), state.faded)
    });
    assert_eq!((error, faded), (None, false));
    assert_eq!(tap_plus(&view, cx), [(3, EventKind::Click)]);
}

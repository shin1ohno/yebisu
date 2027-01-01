//! The pages over the whole app: before and after the session. The owner's own
//! host may be open under them, and nothing meant for a page reaches it.
use super::*;

#[gpui::test]
fn the_start_page_covers_the_app_and_begins_by_touch(cx: &mut TestAppContext) {
    let bench = Bench::new("view-start");
    let (view, cx) = bench.launch(catalog(), cx);
    draw(&view, cx);
    assert!(cx.debug_bounds("device-check-continue").is_none());
    // Without a host the first thing under it is a field for one.
    let typing = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.focus.focus(window, cx);
                this.accepts_text_input(window, cx)
            })
        })
    };
    assert!(!typing(&view, cx), "no keyboard over the page");
    // The app under the page takes no touch.
    cx.simulate_click(point(px(5.), px(995.)), Modifiers::none());
    finger(cx, "device-check-begin");
    draw(&view, cx);
    bounds(cx, "device-check-ready");
    view.update(cx, |this, _| {
        assert_eq!(
            this.device_check.run().map(|run| run.phase.clone()),
            Some(Phase::Setup)
        );
    });
}

const OWN: &str = "owner@own-host";

/// The owner's own host on the screen, as the launch restore brings it.
pub(super) fn own_host(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
) -> mpsc::Receiver<ClientMessage> {
    let (client, wire) =
        crate::mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, cx| {
        let hidden = crate::terminal_view::TerminalView {
            test_client: Some(client),
            ..Default::default()
        };
        this.board.hidden.insert(OWN.into(), hidden);
        this.select_host_kind(OWN, crate::shell::HerdrKind::Herdr1);
        this.start_host_connection(OWN.into(), cx);
    });
    wait(view, cx, "the host", |this| {
        this.terminal.live.surface.is_some()
    });
    draw(view, cx);
    wire
}

/// Everything a hand can type: a letter UIKit hands over, a composition that is
/// confirmed, a key and a chord. How much of it reached the host.
pub(super) fn types(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &mpsc::Receiver<ClientMessage>,
) -> usize {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.replace_text_in_range(None, "x", window, cx);
            this.replace_and_mark_text_in_range(None, "に", Some(0..1), window, cx);
            this.replace_text_in_range(None, "に", window, cx);
        });
    });
    cx.simulate_keystrokes("enter ctrl-c");
    cx.run_until_parked();
    reached(view, cx, wire).len()
}

/// At launch the owner's host comes back under the start page, and the hand may
/// be typing already.
#[gpui::test]
fn nothing_typed_under_the_start_page_reaches_the_owners_host(cx: &mut TestAppContext) {
    let bench = Bench::new("view-first");
    let (view, cx) = bench.launch(option_catalog(), cx);
    let wire = own_host(&view, cx);
    bounds(cx, "device-check-sheet");
    let takes_text = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |this, cx| this.accepts_text_input(window, cx)))
    };
    assert!(!takes_text(&view, cx), "no keyboard comes up for it");
    assert_eq!(types(&view, cx, &wire), 0, "under the page");
    // The owner chose the app: it is one like any other, and nothing that was
    // typed before comes now.
    finger(cx, "device-check-normal");
    draw(&view, cx);
    assert_eq!(reached(&view, cx, &wire), Vec::<String>::new());
    draw(&view, cx);
    assert!(takes_text(&view, cx));
    assert!(types(&view, cx, &wire) >= 4, "after the page");
}

/// The setup page of the first stage lies over the owner's host as well, and the
/// owner tries the keyboard there.
#[gpui::test]
fn a_keyboard_tried_on_the_setup_page_types_into_no_host_of_the_owner(cx: &mut TestAppContext) {
    let bench = Bench::new("view-setup");
    let (view, cx) = bench.launch(option_catalog(), cx);
    let wire = own_host(&view, cx);
    finger(cx, "device-check-begin");
    draw(&view, cx);
    bounds(cx, "device-check-ready");
    assert_eq!(types(&view, cx, &wire), 0);
    finger(cx, "terminal-input");
    assert!(types(&view, cx, &wire) >= 4, "after a tap");
}

/// The hand still types when the last gesture closes, and the page that says so
/// lies over the owner's own host, which is back on the screen.
#[gpui::test]
fn nothing_typed_under_the_last_page_reaches_the_owners_host(cx: &mut TestAppContext) {
    let bench = Bench::new("view-last");
    let (view, cx) = bench.launch(option_catalog(), cx);
    let wire = own_host(&view, cx);
    first_turn(&view, cx);
    finger(cx, "terminal-input");
    assert!(
        types(&view, cx, &wire) >= 4,
        "before, it is an app like any"
    );
    received("abc");
    poll_ahead(&view, cx, Duration::ZERO);
    poll_ahead(&view, cx, Duration::from_secs(5));
    draw(&view, cx);
    bounds(cx, "device-check-close");
    assert_eq!(types(&view, cx, &wire), 0, "under the page");
    finger(cx, "device-check-close");
    draw(&view, cx);
    assert_eq!(types(&view, cx, &wire), 0, "before a tap");
    finger(cx, "terminal-input");
    assert!(types(&view, cx, &wire) >= 4, "after a tap");
}

#[gpui::test]
fn no_touch_goes_through_the_start_page_to_an_open_terminal(cx: &mut TestAppContext) {
    let bench = Bench::new("view-page");
    let (view, cx) = bench.launch(catalog(), cx);
    let wire = answer_dials(&view, cx);
    view.update(cx, |this, cx| {
        let address = practice::address("h1");
        this.select_host_kind(&address, crate::shell::HerdrKind::Herdr1);
        this.start_host_connection(address, cx);
    });
    wait(&view, cx, "the host", |this| {
        this.terminal.live.surface.is_some()
    });
    draw(&view, cx);
    bounds(cx, "device-check-sheet");
    let before = untouched(&view, cx);
    reached(&view, cx, &wire);
    let beside = point(px(600.), px(920.));
    assert!(before.grid.contains(&beside));
    assert!(!bounds(cx, "device-check-sheet").contains(&beside));
    touch(cx, TouchPhase::Started, beside);
    cx.executor().advance_clock(Duration::from_secs(1));
    touch(cx, TouchPhase::Moved, beside + point(px(0.), px(-200.)));
    touch(cx, TouchPhase::Ended, beside + point(px(0.), px(-200.)));
    cx.simulate_click(beside, Modifiers::none());
    let sidebar = bounds(cx, "shell-sidebar-toggle").center();
    let mode = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.sidebar_user_mode())
    };
    let full = mode(&view, cx);
    cx.simulate_click(sidebar, Modifiers::none());
    draw(&view, cx);
    assert_eq!(mode(&view, cx), full);
    assert_eq!(untouched(&view, cx), before);
    assert_eq!(reached(&view, cx, &wire), Vec::<String>::new());
    // The same tap reaches the sidebar once the page is gone.
    press(&view, cx, Press::Normal);
    draw(&view, cx);
    cx.simulate_click(sidebar, Modifiers::none());
    assert_ne!(mode(&view, cx), full);
}

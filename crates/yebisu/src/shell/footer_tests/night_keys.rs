//! The night screens against a real peer: while one is open no key and no
//! text reaches the terminal, and no new size either, also when the search
//! field's keyboard takes half of the window (docs/night-replay.md, "iPad").
use super::{forward_keys::pane_input, *};
use crate::shell::{
    footer::keys::KeyOwner,
    night::{Screen, fake::Fake},
};
use gpui::{Edges, WindowInsets};

fn resizes(wire: &mpsc::Receiver<ClientMessage>) -> usize {
    drain(wire, Duration::from_millis(200))
        .into_iter()
        .filter(|message| matches!(message, ClientMessage::ClientShellResize { .. }))
        .count()
}

fn redraw(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        cx.notify();
    });
    cx.run_until_parked();
}

fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, screen: Screen) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.open_night(screen, window, cx), "{screen:?}");
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn night_screen_keys_never_reach_the_terminal(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    view.update(cx, |this, _| this.use_fake_night(Fake::night_of_twenty()));
    cx.update(|window, cx| view.update(cx, |this, cx| this.terminal_focus.focus(window, cx)));
    cx.run_until_parked();
    drain(&wire, Duration::from_millis(100));
    // Positive control: with the terminal focused, a letter reaches the shell.
    cx.simulate_keystrokes("a");
    assert!(
        !pane_input(&view, cx, &wire).is_empty(),
        "positive control: the letter must reach the shell"
    );
    for (screen, player) in [
        (Screen::Report, false),
        (Screen::Search, false),
        (Screen::Report, true),
    ] {
        open(&view, cx, screen);
        if player {
            cx.update(|window, cx| {
                view.update(cx, |this, cx| this.night_open_fact(1, 0, window, cx));
            });
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            view.update(cx, |this, _| {
                assert_eq!(this.key_owner(), KeyOwner::Night);
                assert!(this.input_modal());
                assert!(!this.terminal_owns_text_input());
                assert!(!this.terminal_focus.is_focused(window));
            });
        });
        cx.simulate_keystrokes("l s enter ctrl-c tab up space");
        cx.simulate_input("rm -rf");
        cx.run_until_parked();
        let sent = pane_input(&view, cx, &wire);
        assert!(
            sent.is_empty(),
            "input reached the shell under {screen:?}, player {player}: {sent:?}"
        );
        cx.update(|window, cx| view.update(cx, |this, cx| this.close_night(window, cx)));
        redraw(&view, cx);
        cx.update(|window, cx| {
            view.update(cx, |this, _| {
                assert_eq!(this.key_owner(), KeyOwner::Terminal);
                assert!(this.terminal_owns_text_input());
                assert!(
                    this.terminal_focus.is_focused(window),
                    "the focus did not return after {screen:?}"
                );
            });
        });
        cx.simulate_keystrokes("z");
        assert!(
            !pane_input(&view, cx, &wire).is_empty(),
            "keys did not return to the terminal after {screen:?}"
        );
    }
}

/// The decision this screen stands on: it replaces the terminal. An overlay
/// would leave the canvas in the frame, and the keyboard would shrink it.
#[gpui::test]
fn the_search_keyboard_sends_no_size_to_the_host(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    view.update(cx, |this, _| this.use_fake_night(Fake::night_of_twenty()));
    redraw(&view, cx);
    let _ = resizes(&wire);
    let keyboard = |view: &Entity<Smoke>, cx: &mut VisualTestContext, height: f32| {
        view.update(cx, |this, _| {
            this.shell.fit.insets = (height > 0.).then(|| WindowInsets {
                ime: Edges {
                    bottom: px(height),
                    ..Edges::default()
                },
                ..WindowInsets::default()
            });
        });
        redraw(view, cx);
    };
    // Positive control: the same keyboard over the terminal does resize it.
    keyboard(&view, cx, 400.);
    assert!(resizes(&wire) > 0, "the control sent no size");
    keyboard(&view, cx, 0.);
    let _ = resizes(&wire);

    open(&view, cx, Screen::Search);
    keyboard(&view, cx, 400.);
    cx.simulate_input("cargo");
    redraw(&view, cx);
    assert_eq!(resizes(&wire), 0, "the search resized the terminal");
    // The list ends above the keyboard.
    let search = cx
        .debug_bounds("night-search")
        .unwrap_or_else(|| panic!("no search"));
    assert_eq!(search.bottom(), px(600.));

    // A window that changes its size under a night screen neither.
    keyboard(&view, cx, 0.);
    cx.simulate_resize(size(px(744.), px(1000.)));
    redraw(&view, cx);
    assert_eq!(resizes(&wire), 0);
    // Back at the old size there is nothing to say at all.
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_night(window, cx)));
    redraw(&view, cx);
    assert_eq!(resizes(&wire), 0, "closing resized the terminal");
}

//! What happens around an open composition: the program draws, the window
//! changes, the text is committed, replaced or dropped.
use super::*;
use gpui::{Edges, WindowInsets};
use sheprd_client::ClientEvent;

const TEXT_CELLS: [(&str, usize); 4] = [("に", 2), ("ほ", 2), ("ん", 2), ("ご", 2)];

fn marked(stage: &mut Stage<'_>) -> String {
    stage.view.read_with(stage.cx, |this, _| {
        this.terminal.input.composition.text.clone()
    })
}

#[gpui::test]
fn the_program_draws_moves_and_clears_under_a_composition(cx: &mut TestAppContext) {
    Stage::both(cx, Layout::Single, |stage| {
        stage.show("Herdr", 4, 1);
        stage.mark("にほんご", Some(2..4));
        for (row, x, y, visible) in [
            ("Herdr", 4, 1, true),
            ("更新 output", 9, 6, true),
            ("", 0, 0, true),
            ("scrolled", 4, -1, true),
            ("tui", 12, 3, false),
        ] {
            stage.show_with(row, x, y, |surface| {
                if let Some(cursor) = &mut surface.frame.cursor {
                    cursor.visible = visible;
                }
            });
            stage.check(&TEXT_CELLS, x, y);
        }
        // Herdr 2 sends no cursor while the pane shows its history.
        stage.show_with("", 4, 1, |surface| surface.frame.cursor = None);
        stage.check(&TEXT_CELLS, 0, 0);
        stage.show("Herdr", 4, 1);
        stage.check(&TEXT_CELLS, 4, 1);
        stage.nothing_sent();
        stage.commit("日本語");
        assert_eq!(stage.sent(), "日本語");
        stage.nothing_sent();
    });
}

/// Metadata runs ahead of the screen it belongs to: the old pair stays.
#[gpui::test]
fn metadata_ahead_of_its_screen_keeps_the_composition(cx: &mut TestAppContext) {
    let mut stage = Stage::new(cx, false, Layout::Single);
    stage.show("Herdr", 4, 1);
    stage.mark("にほんご", None);
    let ahead = |live: &mut crate::live::Live| {
        let mut snapshot = live
            .snapshot
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("snapshot"));
        snapshot.revision += 1;
        live.apply(ClientEvent::Snapshot(Arc::new(snapshot)));
    };
    stage.act(|this, _, cx| {
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => ahead(&mut live),
            Err(_) => panic!("inbox"),
        }
        this.poll_terminal(cx);
    });
    stage.check(&TEXT_CELLS, 4, 1);
    stage.commit("日本語");
    assert_eq!(stage.sent(), "日本語");
}

/// The new size's screen has not come yet, then it has.
#[gpui::test]
fn a_new_size_keeps_the_composition_in_the_window(cx: &mut TestAppContext) {
    type Change = fn(&mut Smoke);
    type Step = (&'static str, f32, f32, Box<dyn Fn(&mut Smoke)>);
    let keyboard = |height: f32| {
        move |this: &mut Smoke| {
            this.shell.fit.insets = Some(WindowInsets {
                ime: Edges {
                    bottom: px(height),
                    ..Edges::default()
                },
                ..WindowInsets::default()
            });
        }
    };
    let changes: Vec<Step> = vec![
        ("portrait", 834., 1194., Box::new(|_| ())),
        ("landscape", 1194., 834., Box::new(|_| ())),
        ("keyboard docks", 1194., 834., Box::new(keyboard(380.))),
        ("keyboard leaves", 1194., 834., Box::new(keyboard(0.))),
        ("compact", 400., 834., Box::new(|_| ())),
        ("wide", 1194., 834., Box::new(|_| ())),
        (
            "dense",
            1194.,
            834.,
            Box::new((|this| this.terminal.compact ^= true) as Change),
        ),
        (
            "large text",
            1194.,
            834.,
            Box::new((|this| this.terminal.font.size = Some(22.)) as Change),
        ),
    ];
    Stage::both(cx, Layout::Single, |stage| {
        for (x, y) in [(4, 1), (-1, -1), (-20, -1)] {
            stage.show("ab", x, y);
            stage.mark("にほんご", Some(2..4));
            for (name, width, height, change) in &changes {
                stage.view.update(stage.cx, |this, cx| {
                    change(this);
                    cx.notify();
                });
                PAINTED.with_borrow_mut(Vec::clear);
                stage.cx.simulate_resize(size(px(*width), px(*height)));
                stage.cx.run_until_parked();
                assert_eq!(marked(stage), "にほんご", "{name}");
                stage.agrees(name);
                // A window on its way asks for no size before it rests.
                crate::terminal_view::settle::settled(stage.cx);
                stage.show("ab", x, y);
                stage.check(&TEXT_CELLS, x, y);
            }
            stage.view.update(stage.cx, |this, _| {
                this.terminal.compact = false;
                this.terminal.font.size = None;
            });
            stage.mark("", None);
        }
        stage.nothing_sent();
    });
}

#[gpui::test]
fn a_popup_that_opens_takes_the_input_and_drops_the_text(cx: &mut TestAppContext) {
    for core in [false, true] {
        let mut stage = Stage::new(cx, core, Layout::Single);
        stage.mark("にほんご", None);
        stage.layout = Layout::Popup;
        stage.show("ab", 2, 1);
        assert_eq!(marked(&mut stage), "");
        stage.commit("日本語");
        stage.nothing_sent();
        stage.act(|this, _, _| this.terminal.input.fresh_gesture());
        stage.mark("にほんご", Some(0..1));
        stage.check(&TEXT_CELLS, 2, 1);
    }
}

#[gpui::test]
fn only_a_commit_reaches_the_program_and_only_once(cx: &mut TestAppContext) {
    Stage::both(cx, Layout::Single, |stage| {
        stage.show("Herdr", 4, 1);
        let before = stage.drawn();
        for step in ["n", "に", "にh", "にほ", "日本"] {
            stage.mark(step, None);
            stage.nothing_sent();
        }
        stage.commit("日本");
        assert_eq!(stage.sent(), "日本");
        assert!(stage.drawn() == before, "the composition left cells behind");
        // The IME cancels: an empty mark, or its text replaced by nothing.
        stage.mark("か", None);
        stage.mark("", None);
        stage.mark("か", None);
        stage.commit("");
        stage.nothing_sent();
        // Typing over the marked text sends what is typed, not the mark.
        stage.mark("か", None);
        stage.commit("a");
        assert_eq!(stage.sent(), "a");
        // UIKit drops the mark itself: what comes late has no composition.
        stage.mark("か", None);
        stage.act(|this, window, cx| this.unmark_text(window, cx));
        assert_eq!(marked(stage), "");
        stage.commit("か");
        stage.nothing_sent();
    });
}

/// The other host's terminal never gets the text of this one.
#[gpui::test]
fn a_commit_after_a_host_switch_is_dropped(cx: &mut TestAppContext) {
    for core in [false, true] {
        let mut stage = Stage::new(cx, core, Layout::Single);
        stage.mark("にほんご", None);
        stage.view.update(stage.cx, |this, cx| {
            this.select_host("another");
            cx.notify();
        });
        stage.act(|this, window, cx| this.replace_text_in_range(None, "日本語", window, cx));
        assert_eq!(marked(&mut stage), "");
        stage.nothing_sent();
    }
}

/// UIKit moves the caret in the marked text and deletes part of it.
#[gpui::test]
fn an_edit_of_the_marked_text_moves_the_caret_and_sends_nothing(cx: &mut TestAppContext) {
    Stage::both(cx, Layout::Single, |stage| {
        stage.show("Herdr", 4, 1);
        stage.mark("にほんご", None);
        for selected in [1..1, 0..3, 4..4, 0..0] {
            stage.act(|this, window, cx| {
                this.set_selected_text_range(selected.clone(), window, cx);
                let read = this
                    .selected_text_range(false, window, cx)
                    .map(|selection| selection.range);
                assert_eq!(read, Some(selected));
            });
            stage.check(&TEXT_CELLS, 4, 1);
        }
        stage.act(|this, window, cx| this.replace_text_in_range(Some(1..3), "", window, cx));
        stage.check(&[("に", 2), ("ご", 2)], 4, 1);
        stage.nothing_sent();
        stage.commit("二期");
        assert_eq!(stage.sent(), "二期");
    });
}

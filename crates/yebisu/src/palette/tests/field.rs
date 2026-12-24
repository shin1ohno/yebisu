#![cfg(any())] // PORTING: not adapted to the input port yet
use crate::palette::field::Field;
use gpui::{
    Bounds, ClipboardItem, EntityInputHandler, KeyDownEvent, Keystroke, TestAppContext, px, size,
};

#[gpui::test]
fn composition_bounds_follow_the_painted_field_after_resize(cx: &mut TestAppContext) {
    let (view, cx, _) = super::support::connected(cx, true);
    cx.simulate_resize(size(px(1366.), px(1024.)));
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    let field = view.read_with(cx, |this, _| {
        let Some(session) = this.actions.palette.session.as_ref() else {
            panic!("field missing")
        };
        session.field.clone()
    });
    let mut previous = None;
    for viewport in [size(px(1366.), px(1024.)), size(px(700.), px(1024.))] {
        cx.simulate_resize(viewport);
        cx.run_until_parked();
        cx.update(|window, cx| {
            let qa = view.read(cx).palette_qa(window);
            let Some(rect) = qa["field_bounds"].as_array() else {
                panic!("field not painted: {qa}")
            };
            let Some(x) = rect[0].as_f64() else {
                panic!("missing field x")
            };
            let Some(y) = rect[1].as_f64() else {
                panic!("missing field y")
            };
            let actual = field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "変😀", None, window, cx);
                field.bounds_for_range(0..1, Bounds::default(), window, cx)
            });
            let Some(actual) = actual else {
                panic!("candidate bounds missing")
            };
            assert!(
                (f32::from(actual.origin.x) - x as f32).abs() < 1.,
                "candidate is not at painted field: {actual:?}, {qa}"
            );
            assert!(
                (f32::from(actual.origin.y) - y as f32).abs() < 1.,
                "candidate is not at painted field: {actual:?}, {qa}"
            );
            if let Some(old) = previous {
                assert_ne!(old, x, "field did not move on resize");
            }
            previous = Some(x);
        });
    }
}

#[gpui::test]
fn marked_unicode_and_partial_cut_stay_in_palette_field(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| Field::new(cx));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "pre::post", window, cx);
            field.replace_and_mark_text_in_range(Some(4..4), "変😀中", Some(1..3), window, cx);
            assert_eq!(field.input.marked, Some(4..8));
            assert_eq!(field.input.selected, 5..7);
            field.cut(window, cx);
            assert_eq!(field.input.text, "pre:変中:post");
            assert_eq!(field.input.marked, Some(4..6));
            assert_eq!(field.text_length_utf16(window, cx), Some(11));
            field.unmark_text(window, cx);
            assert_eq!(field.input.marked, None);
        });
    });
}

#[gpui::test]
fn direct_native_insertion_is_bounded_and_can_recover(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| Field::new(cx));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "東京😀", window, cx);
            assert_eq!(field.query(), Some("東京😀"));
            let too_large = "a".repeat(sheprd_client::scrollback::MAX_SEARCH_QUERY_BYTES + 1);
            field.replace_text_in_range(None, &too_large, window, cx);
            assert_eq!(field.query(), None);
            assert_eq!(field.input.text, "東京😀");
            field.replace_text_in_range(None, "x", window, cx);
            assert_eq!(field.query(), Some("東京😀x"));
        });
    });
}

#[gpui::test]
fn field_clipboard_stays_local(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| Field::new(cx));
    cx.write_to_clipboard(ClipboardItem::new_string("貼付😀".into()));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            let Ok(keystroke) = Keystroke::parse("cmd-v") else {
                panic!("invalid paste chord")
            };
            field.key(
                &KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            assert_eq!(field.input.text, "貼付😀");
            let Ok(keystroke) = Keystroke::parse("cmd-a") else {
                panic!("invalid select-all chord")
            };
            field.key(
                &KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            assert_eq!(field.input.selected, 0..4);
            field.cut(window, cx);
            assert!(field.input.text.is_empty());
        });
    });
}

#[gpui::test]
fn native_insert_updates_results_without_keydown(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        let field = view.read_with(cx, |this, _| {
            let Some(session) = this.actions.palette.session.as_ref() else {
                panic!("missing field")
            };
            session.field.clone()
        });
        let _composition_probe = view.update(cx, |_, cx| {
            cx.subscribe(&field, |this, _, event, _| {
                if matches!(event, crate::palette::field::Event::Changed) {
                    assert!(
                        this.terminal.input.composition.text.is_empty(),
                        "palette text reached terminal composition"
                    );
                }
            })
        });
        view.update(cx, |this, _| {
            let Some(session) = this.actions.palette.session.as_mut() else {
                panic!("missing session")
            };
            session.notice = Some("previous unavailable action".into());
        });
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_text_in_range(None, "Split", window, cx)
            });
        });
        view.read_with(cx, |this, _| {
            assert!(
                this.terminal.input.composition.text.is_empty(),
                "palette text reached terminal composition"
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let this = view.read(cx);
            let rows = this.palette_catalog();
            let ranked = crate::palette::model::rank_matches(&rows, "Split");
            let Some(index) = ranked.first() else {
                panic!("missing Split result")
            };
            let qa = this.palette_qa(window);
            let Some(session) = this.actions.palette.session.as_ref() else {
                panic!("missing session")
            };
            assert!(
                session.notice.is_none(),
                "query change must clear the previous notice"
            );
            assert_eq!(qa["query"], "Split", "{qa}");
            assert!(
                this.terminal.input.composition.text.is_empty(),
                "palette text reached terminal composition"
            );
            assert_eq!(qa["selected_id"], rows[*index].info.name, "{qa}");
            assert_eq!(qa["session"], qa["painted_session"], "{qa}");
            assert!(qa["selected_bounds"].is_array(), "{qa}");
        });
        assert!(!wire.observed_contains("Split"));
    }
}

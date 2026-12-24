//! The palette's field: text of the input core, drawn and queried where the
//! panel is, and never the terminal's.
use super::support::{Wire, connected, field, on, open, type_text};
use crate::{app::Smoke, edit_menu::EditAction, input_port::world::field as fields};
use gpui::{
    Bounds, ClipboardItem, Entity, EntityInputHandler, TestAppContext, VisualTestContext, px, size,
};
use sheprd_client::scrollback::MAX_SEARCH_QUERY_BYTES;

fn opened<'a>(
    cx: &'a mut TestAppContext,
    core: bool,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, core);
    open(&view, cx);
    (view, cx, wire)
}

#[gpui::test]
fn composition_bounds_follow_the_painted_field_after_resize(cx: &mut TestAppContext) {
    let (view, cx, _wire) = opened(cx, true);
    let mut previous = None;
    for viewport in [size(px(1366.), px(1024.)), size(px(700.), px(1024.))] {
        cx.simulate_resize(viewport);
        cx.run_until_parked();
        on(&view, cx, |this, window, cx| {
            this.replace_and_mark_text_in_range(None, "変😀", None, window, cx);
        });
        cx.run_until_parked();
        on(&view, cx, |this, window, cx| {
            let qa = this.palette_qa(window);
            let origin = |index: usize| {
                qa["field_bounds"][index]
                    .as_f64()
                    .unwrap_or_else(|| panic!("field not painted: {qa}")) as f32
            };
            let (x, y) = (origin(0), origin(1));
            let actual = this
                .bounds_for_range(0..1, Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("candidate bounds missing"));
            assert!(
                (f32::from(actual.origin.x) - x).abs() < 1.
                    && (f32::from(actual.origin.y) - y).abs() < 1.,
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
    let (view, cx, wire) = opened(cx, false);
    type_text(&view, cx, "pre::post");
    on(&view, cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(Some(4..4), "変😀中", Some(1..3), window, cx);
        assert_eq!(field(this).marked(), Some(4..8));
        assert_eq!(field(this).selected(), 5..7);
        assert!(this.edit_composition(EditAction::Cut, window, cx));
        assert_eq!(field(this).text(), "pre:変中:post");
        assert_eq!(field(this).marked(), Some(4..6));
        assert_eq!(this.text_length_utf16(window, cx), Some(11));
        this.unmark_text(window, cx);
        assert_eq!(field(this).marked(), None);
        assert_eq!(field(this).text(), "pre:変中:post");
    });
    assert!(!wire.observed_contains("post"));
}

/// Text the field has no room for is refused whole and said where the
/// person looks; the field and its results stay as they are.
#[gpui::test]
fn direct_native_insertion_is_bounded_and_can_recover(cx: &mut TestAppContext) {
    let (view, cx, _wire) = opened(cx, false);
    type_text(&view, cx, "東京😀");
    type_text(&view, cx, &"a".repeat(MAX_SEARCH_QUERY_BYTES + 1));
    let notice = |this: &Smoke| {
        let session = this.actions.palette.session.as_ref();
        session.and_then(|session| session.notice.clone())
    };
    view.read_with(cx, |this, _| {
        assert_eq!(field(this).text(), "東京😀");
        assert!(notice(this).is_some(), "nobody was told");
    });
    type_text(&view, cx, "x");
    view.read_with(cx, |this, _| {
        assert_eq!(field(this).text(), "東京😀x");
        assert_eq!(notice(this), None);
    });
}

#[gpui::test]
fn field_clipboard_stays_local(cx: &mut TestAppContext) {
    let (view, cx, wire) = opened(cx, false);
    cx.write_to_clipboard(ClipboardItem::new_string("貼付😀".into()));
    cx.simulate_keystrokes("cmd-v");
    view.read_with(cx, |this, _| assert_eq!(field(this).text(), "貼付😀"));
    cx.simulate_keystrokes("cmd-a");
    view.read_with(cx, |this, _| assert_eq!(field(this).selected(), 0..4));
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    cx.simulate_keystrokes("cmd-x");
    view.read_with(cx, |this, _| assert!(field(this).is_empty()));
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("貼付😀"));
    // Two lines are no query.
    cx.write_to_clipboard(ClipboardItem::new_string("two\nlines".into()));
    cx.simulate_keystrokes("cmd-v");
    view.read_with(cx, |this, _| assert!(field(this).is_empty()));
    assert!(!wire.observed_contains("貼付"));
}

#[gpui::test]
fn native_insert_updates_results_without_keydown(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = opened(cx, core);
        view.update(cx, |this, _| {
            let session = this.actions.palette.session.as_mut();
            session.unwrap_or_else(|| panic!("no session")).notice =
                Some("previous unavailable action".into());
        });
        type_text(&view, cx, "Split");
        cx.update(|window, cx| {
            let this = view.read(cx);
            let rows = this.palette_catalog();
            let ranked = crate::palette::model::rank_matches(&rows, "Split");
            let Some(index) = ranked.first() else {
                panic!("missing Split result")
            };
            let qa = this.palette_qa(window);
            let session = this.actions.palette.session.as_ref();
            assert!(
                session.is_some_and(|session| session.notice.is_none()),
                "query change must clear the previous notice"
            );
            assert!(
                !this.composing_at_terminal(),
                "palette text reached terminal composition"
            );
            assert_eq!(qa["query"], "Split", "{qa}");
            assert_eq!(qa["selected_id"], rows[*index].info.name, "{qa}");
            assert_eq!(qa["session"], qa["painted_session"], "{qa}");
            assert!(qa["selected_bounds"].is_array(), "{qa}");
        });
        assert!(!wire.observed_contains("Split"));
    }
}

/// A tap puts the caret where it is, and what is typed goes there.
#[gpui::test]
fn a_tap_places_the_caret(cx: &mut TestAppContext) {
    let (view, cx, _wire) = opened(cx, false);
    type_text(&view, cx, "sidebar");
    cx.run_until_parked();
    let drawn = cx
        .debug_bounds("palette-field")
        .unwrap_or_else(|| panic!("palette field not painted"));
    let third = on(&view, cx, |this, window, cx| {
        this.bounds_for_range(3..3, drawn, window, cx)
            .unwrap_or_else(|| panic!("no caret bounds"))
    });
    let at = gpui::point(third.origin.x + px(1.), drawn.center().y);
    cx.simulate_click(at, gpui::Modifiers::none());
    type_text(&view, cx, "X");
    view.read_with(cx, |this, _| {
        assert_eq!(this.field_text(fields::PALETTE), Some("sidXebar"));
    });
}

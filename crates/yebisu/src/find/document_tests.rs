//! What the text callbacks answer for the search field; UIKit's own queries
//! need the native probe.
#![allow(clippy::unwrap_used)]
use super::regression_tests::{compose_in_the_middle, edit, install, on, open, typed};
use crate::{app::Smoke, edit_menu::EditAction};
use gpui::{EntityInputHandler, TestAppContext};

#[gpui::test]
fn d6_document_length_includes_suffix_after_caret_and_partial_emoji_cut(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, _receipts) = crate::find::peer::connect_quiet(false).unwrap();
    install(&view, cx, "d6", client);
    open(&view, cx);
    edit(&view, cx, "abcdef");
    on(&view, cx, |this, window, cx| {
        this.set_selected_text_range(3..3, window, cx);
        assert_eq!(
            this.text_length_utf16(window, cx),
            Some(6),
            "D6 document end omitted suffix after caret"
        );
        assert_eq!(
            this.selected_text_range(false, window, cx).unwrap().range,
            3..3
        );
        let mut actual = None;
        let after = this.text_for_range(3..6, &mut actual, window, cx);
        assert_eq!(after.as_deref(), Some("def"));
        assert_eq!(actual, Some(3..6));
    });
    compose_in_the_middle(&view, cx);
    on(&view, cx, |this, window, cx| {
        let mut actual = None;
        assert_eq!(
            this.text_length_utf16(window, cx),
            Some(13),
            "D6 marked document omitted suffix"
        );
        assert!(this.edit_composition(EditAction::Cut, window, cx));
        assert_eq!(typed(this).text(), "pre:変中:post");
        assert_eq!(typed(this).marked(), Some(4..6));
        assert_eq!(typed(this).selected(), 5..5);
        assert_eq!(
            this.text_length_utf16(window, cx),
            Some(11),
            "D6 Cut document omitted suffix"
        );
        let suffix = this.text_for_range(6..11, &mut actual, window, cx);
        assert_eq!(suffix.as_deref(), Some(":post"));
    });
}

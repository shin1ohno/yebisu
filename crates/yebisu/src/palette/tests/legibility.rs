use super::support::connected;
use crate::theme_picker::{
    SUPPORTED,
    legibility::{READABLE, black_on_black, field_contrast},
};
use gpui::{TestAppContext, px, size};

const FIELD: &str = "palette-field";

/// Under every theme the placeholder and the typed query can be read in the
/// command palette's field.
#[gpui::test]
fn issue_824_the_palette_query_is_readable_in_every_theme(cx: &mut TestAppContext) {
    for theme in SUPPORTED.iter().copied() {
        let (view, cx, _wire) = connected(cx, false);
        cx.simulate_resize(size(px(1180.), px(820.)));
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.local_theme = theme;
                this.toggle_palette(window, cx)
                    .unwrap_or_else(|e| panic!("palette: {e}"));
                cx.notify();
            });
        });
        cx.run_until_parked();
        let placeholder = field_contrast(cx, FIELD);
        assert!(placeholder >= READABLE, "{theme:?} empty: {placeholder}");
        cx.simulate_input("new");
        cx.run_until_parked();
        let field = view.read_with(cx, |this, _| {
            let session = this.actions.palette.session.as_ref();
            session.map(|session| session.field.clone())
        });
        let field = field.unwrap_or_else(|| panic!("the palette closed"));
        assert_eq!(
            field.read_with(cx, |field, _| field.input.text.clone()),
            "new"
        );
        let query = field_contrast(cx, FIELD);
        assert!(query >= READABLE, "{theme:?} query: {query}");

        // The check sees a palette nobody could read.
        field.update(cx, |field, cx| {
            field.painter.set_appearance(14., 20., black_on_black());
            cx.notify();
        });
        cx.run_until_parked();
        let unreadable = field_contrast(cx, FIELD);
        assert!(unreadable < READABLE, "black on black: {unreadable}");
    }
}

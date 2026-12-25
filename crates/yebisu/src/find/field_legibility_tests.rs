use crate::{
    app::Smoke,
    theme_picker::{
        SUPPORTED,
        legibility::{READABLE, black_on_black, field_contrast},
    },
};
use gpui::{TestAppContext, px, size};
use std::time::{Duration, Instant};

const FIELD: &str = "terminal-search-field";

/// Under every theme the placeholder and the typed query can be read in Find.
#[gpui::test]
fn issue_824_the_find_query_is_readable_in_every_theme(cx: &mut TestAppContext) {
    for theme in SUPPORTED.iter().copied() {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1180.), px(820.)));
        let (client, _receipts) =
            crate::find::peer::connect().unwrap_or_else(|e| panic!("Find peer: {e}"));
        view.update(cx, |this, _| {
            this.select_host("find-legibility");
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
            this.local_theme = theme;
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.live.surface.is_some() && this.terminal.live.connected
        }) {
            assert!(Instant::now() < deadline, "the Find peer has no surface");
            std::thread::sleep(Duration::from_millis(5));
        }
        cx.run_until_parked();
        cx.update(|window, cx| view.update(cx, |this, cx| this.open_find(window, cx)));
        cx.run_until_parked();
        let placeholder = field_contrast(cx, FIELD);
        assert!(placeholder >= READABLE, "{theme:?} empty: {placeholder}");
        cx.simulate_input("new");
        cx.run_until_parked();
        let field = view.read_with(cx, |this, _| {
            this.find.as_ref().map(|bar| bar.field.clone())
        });
        let field = field.unwrap_or_else(|| panic!("Find closed"));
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

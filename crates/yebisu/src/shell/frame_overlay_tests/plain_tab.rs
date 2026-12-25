//! herdr-app#1893: a new tab is a plain shell, from the wide window's tab row
//! and from the compact window's … menu.
use super::*;

#[gpui::test]
fn issue_1893_a_new_tab_needs_no_agent_in_a_wide_or_a_compact_window(cx: &mut TestAppContext) {
    for (width, taps) in [
        (1210., &["shell-new-tab"][..]),
        (
            340.,
            &["shell-compact-more-actions", "shell-overflow-item-New tab"],
        ),
    ] {
        let host = crate::core_mock::Host::default();
        let (backend, _wire) = host
            .recorded(false)
            .unwrap_or_else(|e| panic!("mock core: {e}"));
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(width), px(834.)));
        view.update(cx, |this, cx| {
            this.select_host("plain-tab");
            this.connect_core_using(cx, move |_| Ok(backend));
        });
        let tabs = |cx: &mut VisualTestContext, count: usize| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                cx.notify();
                this.terminal.live.connected && this.row_tabs().len() == count
            }) {
                assert!(Instant::now() < deadline, "{width}: not {count} tabs");
                std::thread::sleep(Duration::from_millis(5));
            }
            cx.run_until_parked();
        };
        tabs(cx, 1);
        let before = host.doc().runs().len();
        for selector in taps {
            let at = bounds(cx, selector).center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        }
        tabs(cx, 2);
        let runs = host.doc().runs();
        assert_eq!(runs.len(), before + 1, "{width}: {runs:?}");
        let argv = &runs[before]["argv"];
        assert!(
            argv.as_array().is_none_or(Vec::is_empty),
            "{width}: the tab started {argv} and not a shell"
        );
        view.update(cx, |this, _| {
            this.terminal.core.take();
        });
    }
}

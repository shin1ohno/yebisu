//! A search Herdr never answers times out after three seconds.
use super::regression_tests::install;
use crate::{
    app::Smoke,
    event_loop::tests::{SOON, ago, elapse},
    find::{State, TIMEOUT},
};
use gpui::TestAppContext;
use sheprd_client::scrollback::TextPoint;

#[gpui::test]
fn an_unanswered_search_times_out_without_a_poll(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, _receipts) =
        crate::find::peer::connect_quiet(false).unwrap_or_else(|e| panic!("peer: {e}"));
    install(&view, cx, "find-deadline", client);
    cx.update(|window, app| view.update(app, |this, cx| this.open_find(window, cx)));
    view.update(cx, |this, cx| {
        this.drive_events(cx);
        let Some(bar) = &mut this.find else {
            panic!("no find bar")
        };
        bar.search.set_query("needle");
        let Some(params) = bar.search.next(2, TextPoint::default()) else {
            panic!("no search to send")
        };
        // Sent just short of its limit ago, and nobody will answer it.
        bar.search.sent("lost".into(), &params, ago(TIMEOUT - SOON));
        cx.notify();
    });
    cx.run_until_parked();
    let state = |this: &Smoke| this.find.as_ref().map(|bar| bar.search.state);
    assert_eq!(
        view.read_with(cx, |this, _| state(this)),
        Some(State::Waiting)
    );
    elapse(cx, SOON * 2);
    assert_eq!(
        view.read_with(cx, |this, _| state(this)),
        Some(State::TimedOut)
    );
}

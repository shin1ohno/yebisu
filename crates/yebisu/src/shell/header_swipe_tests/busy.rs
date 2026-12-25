//! What a header swipe must not throw away, and a mailbox that is busy when
//! the finger lifts.
use super::*;
use crate::shell::swipe::touch::{pane, typed, while_busy};
use sheprd_client::Method;

fn status(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| this.terminal.live.status.clone())
}

/// The search belongs to one pane: a turn would close the bar and drop its
/// text, Japanese that is still being composed in it too.
#[gpui::test]
fn a_header_swipe_leaves_an_open_find_bar_alone(cx: &mut TestAppContext) {
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    // The peer with two panes offers no search, so it is made to.
    view.update(cx, |this, _| {
        this.terminal.open = true;
        let live = &mut this.terminal.live;
        live.methods.push(Method::PaneCopySearch.as_str().into());
        let focused = live
            .snapshot
            .as_ref()
            .and_then(|s| s.focused_pane_id.clone());
        let Some((focused, surface)) = focused.zip(live.surface.as_mut()) else {
            panic!("no frame");
        };
        Arc::make_mut(surface).panes = vec![pane(&focused, true, 0, 80)];
        match this.terminal.link.inbox.lock() {
            Ok(mut inbox) => {
                inbox.methods.clone_from(&live.methods);
                inbox.surface.clone_from(&live.surface);
            }
            Err(_) => panic!("inbox"),
        }
    });
    focuses(&receipts);
    let at = header(cx, TAB_ROW);
    let field = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_find(window, cx);
            let bar = this.find.as_ref().unwrap_or_else(|| panic!("the find bar"));
            bar.field.clone()
        })
    });
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            gpui::EntityInputHandler::replace_and_mark_text_in_range(
                field,
                None,
                "にほん",
                None,
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    drag(cx, at, -80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts), Vec::<String>::new(), "Find is open");
    view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.poll_find(cx);
        assert!(this.find.is_some(), "the swipe closed Find");
    });
    assert_eq!(
        field.read_with(cx, |field, _| field.input.text.clone()),
        "にほん"
    );

    cx.update(|window, cx| view.update(cx, |this, cx| this.close_find(window, cx)));
    cx.run_until_parked();
    drag(cx, at, -80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts).len(), 1, "Find is closed");
}

/// Close pane's question names a pane: it stays in front until it is answered.
#[gpui::test]
fn a_header_swipe_waits_for_close_panes_question(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    view.update(cx, |this, cx| {
        this.run_action(Command::ClosePane)
            .unwrap_or_else(|e| panic!("close pane: {e}"));
        assert!(this.shell.panes.close.is_some(), "nothing was asked");
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, at, 80., 0., TouchPhase::Ended);
    stays(&view, cx, 2, "Close pane's question");
    view.update(cx, |this, cx| {
        this.shell.panes.close = None;
        cx.notify();
    });
    settled(&view, cx);
    drag(cx, at, 80., 0., TouchPhase::Ended);
    wait_focus(&view, cx, 1, "the question is gone");
}

/// A name that is being typed is over a tab or a row; a turn would close it.
#[gpui::test]
fn a_header_swipe_waits_for_an_open_name_field(cx: &mut TestAppContext) {
    use crate::shell::rename::{RenameAnchor, tests as rename};
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    view.update(cx, |this, _| {
        this.terminal.open = true;
        let method = Method::WorkspaceRename.as_str().to_owned();
        if !this.terminal.live.methods.contains(&method) {
            this.terminal.live.methods.push(method);
        }
    });
    let fake = rename::install_fake(&view, cx);
    rename::opened(
        &view,
        &fake,
        cx,
        rename::space("w1"),
        RenameAnchor::SpaceRow,
    );
    focuses(&receipts);
    let at = header(cx, TAB_ROW);
    drag(cx, at, -80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts), Vec::<String>::new());
    assert!(view.read_with(cx, |this, _| this.rename_open()));
}

/// Of three panes the second swipe would go to another one than the first. It
/// waits in silence: no request, and no error in the status bar.
#[gpui::test]
fn a_swipe_while_a_pane_change_is_pending_does_nothing(cx: &mut TestAppContext) {
    let (client, receipts, _held) =
        mock_peer::connect_controlled().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let Some(snapshot) = live.snapshot.as_mut() else {
            panic!("no snapshot");
        };
        let snapshot = Arc::make_mut(snapshot);
        let tab = snapshot.focused_tab_id.clone();
        let Some(mut third) = snapshot
            .panes
            .iter()
            .rfind(|pane| Some(&pane.tab_id) == tab.as_ref())
            .cloned()
        else {
            panic!("no pane");
        };
        third.pane_id = "w1:p99".into();
        third.focused = false;
        snapshot.panes.push(third);
        match this.terminal.link.inbox.lock() {
            Ok(mut inbox) => inbox.snapshot.clone_from(&live.snapshot),
            Err(_) => panic!("inbox"),
        }
    });
    focuses(&receipts);
    let at = header(cx, TAB_ROW);
    drag(cx, at, -80., 4., TouchPhase::Ended);
    let shown = status(&view, cx);
    assert!(view.read_with(cx, |this, _| this.terminal.navigating.is_some()));
    drag(cx, at, 80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts).len(), 1);
    assert_eq!(status(&view, cx), shown);
    let there = view.read_with(cx, |this, _| this.pager().map_or(0, |pager| pager.count()));
    assert_eq!(there, 3, "the test had two panes");
}

/// The keys follow the swipe: no other pane gets what is typed next.
#[gpui::test]
fn what_is_typed_after_a_header_swipe_goes_to_the_pane_it_turned_to(cx: &mut TestAppContext) {
    let (view, cx, wire) = three_panes(cx, "header-swipe-keys");
    settled(&view, cx);
    let at = header(cx, TAB_ROW);
    let middle = view.read_with(cx, |this, _| this.terminal.geometry.grid.right()) - px(200.);
    tap(cx, point(middle, at.y + px(400.)));
    let (last, _) = typed(&view, cx, &wire, "before");
    drag(cx, at, 80., 4., TouchPhase::Ended);
    wait_focus(&view, cx, 1, "right goes back");
    pump(&view, cx, "ready", |this| this.terminal.input.ready);
    let (now, seen) = typed(&view, cx, &wire, "after");
    assert_ne!(now, last);
    assert!(seen.iter().all(|(channel, _)| *channel == now), "{seen:?}");
}

/// The compact top bar on Herdr 1, where one pane is drawn at a time.
#[gpui::test]
fn herdr1_gets_one_focus_request_for_one_swipe_on_the_compact_top_bar(cx: &mut TestAppContext) {
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    cx.simulate_resize(size(px(340.), px(1032.)));
    cx.run_until_parked();
    settled(&view, cx);
    focuses(&receipts);
    let at = header(cx, TOP_BAR);
    drag(cx, at, 80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts).len(), 1);
    assert!(
        cx.debug_bounds("shell-compact-tabs").is_none(),
        "the swipe opened the tab list under it"
    );
}

/// A host whose agents write all the time holds the mailbox often; the swipe
/// must not be lost to that, and must not run on a tab that changed.
#[gpui::test]
fn a_header_swipe_that_meets_a_busy_mailbox_still_turns_once(cx: &mut TestAppContext) {
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    focuses(&receipts);
    let before = status(&view, cx);
    let at = header(cx, TAB_ROW);
    let end = at - point(px(80.), px(0.));
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Moved, end);
    while_busy(&view, cx, end, &[TouchPhase::Ended], |_| {});
    assert_eq!(focuses(&receipts).len(), 1, "{}", status(&view, cx));
    assert_eq!(status(&view, cx), before);
}

type Change = fn(&mut Smoke);

/// Kept for a busy mailbox, but not past a change: text that is composed, or
/// another pane that got the focus, in the meantime wins.
#[gpui::test]
fn a_swipe_kept_for_a_busy_mailbox_drops_no_text_and_no_later_choice(cx: &mut TestAppContext) {
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    let at = header(cx, TAB_ROW);
    let end = at - point(px(80.), px(0.));
    let changes: [(&str, Change); 2] = [
        ("a composition", |this| {
            this.terminal.input.fresh_gesture();
            this.refresh_terminal_input();
            this.terminal.input.mark("に", None);
            assert!(this.terminal.input.composition.marked.is_some());
        }),
        ("another host", |this| {
            this.terminal.reconnect.target = "elsewhere".into();
        }),
    ];
    for (what, change) in changes {
        focuses(&receipts);
        finger(cx, TouchPhase::Started, at);
        finger(cx, TouchPhase::Moved, end);
        while_busy(&view, cx, end, &[TouchPhase::Ended], change);
        assert_eq!(focuses(&receipts), Vec::<String>::new(), "{what}");
        view.update(cx, |this, _| this.terminal.input.discard());
    }
}

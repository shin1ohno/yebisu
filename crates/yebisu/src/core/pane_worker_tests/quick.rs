//! Pane commands given at once after a split: the second one counts from
//! the tree the split leaves, not from the one still drawn.
use super::*;
use sheprd_commands::Command as Action;

fn rig(cx: &mut VisualTestContext, view: gpui::Entity<Smoke>, name: &str) -> (Rig, Receipts) {
    let root = root(name);
    let _ = std::fs::remove_dir_all(&root);
    let rig = Rig {
        view,
        root,
        host: crate::core_mock::Host::default(),
        column: Mailbox::detached(),
    };
    let receipts = Rig::start(cx, rig.view.clone(), &rig);
    let size = Size::new(200, 60).unwrap_or_else(|e| panic!("{e}"));
    rig.send(cx, Command::Resize(size));
    rig.until(cx, "first pane", |live| live.status.contains("1 pane(s)"));
    (rig, receipts)
}

/// Runs `actions` in one update: no publication is taken between them.
fn at_once(rig: &Rig, cx: &mut VisualTestContext, actions: &[Action]) {
    rig.view.update(cx, |this, _| {
        for action in actions {
            this.run_action(*action)
                .unwrap_or_else(|e| panic!("{action:?}: {e}"));
        }
    });
}

#[gpui::test]
fn issue_1477_a_direction_right_after_a_split_counts_from_the_new_pane(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (rig, receipts) = rig(cx, view, "quick");
    // One pane is drawn: there is no pane to the left yet.
    let refused = rig
        .view
        .update(cx, |this, _| this.run_action(Action::FocusLeft));
    assert!(refused.is_err(), "nothing on the way, nothing to the left");
    at_once(&rig, cx, &[Action::SplitRight, Action::FocusLeft]);
    rig.until(cx, "two panes, the first in use", |live| {
        live.status.contains("2 pane(s) · active 1")
    });
    let saved = rig.saved();
    assert_eq!((saved.active, saved.ids.len()), (0, 2));
    let first = saved.ids[0].as_str().to_owned();
    // Typed text reaches it.
    rig.view.update(cx, |this, _| {
        let live = &this.terminal.live;
        let to = crate::terminal_input::destination(live, this.terminal.link.generation)
            .unwrap_or_else(|| panic!("destination"));
        assert_eq!(to.target, crate::terminal::InputTarget::Pane(first));
        let text = ClientPaneInputEvent::TextCommit("typed".into());
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .send(Command::Input(to, text))
            .unwrap_or_else(|e| panic!("type: {e}"));
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    // The first pane has the first channel.
    while receipts
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .unwrap_or_else(|e| panic!("typed text: {e}"))
        != (1, b"typed".to_vec())
    {}
    // Past two panes: split the first one, then go on from the new pane.
    // The old neighbour of the first pane is the third of the new tree.
    at_once(&rig, cx, &[Action::SplitRight, Action::FocusRight]);
    rig.until(cx, "the third pane in use", |live| {
        live.status.contains("3 pane(s) · active 3")
    });
    // Two moves at once: the second counts from where the first leads.
    at_once(&rig, cx, &[Action::FocusLeft, Action::FocusLeft]);
    rig.until(cx, "back in the first", |live| {
        live.status.contains("3 pane(s) · active 1")
    });
    at_once(
        &rig,
        cx,
        &[Action::PreviousPane, Action::NextPane, Action::NextPane],
    );
    rig.until(cx, "the second", |live| live.status.contains("active 2"));
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

/// Turning the split moves the panes too: an arrow given at once counts
/// from where they are then.
#[gpui::test]
fn issue_1477_a_direction_right_after_a_turn_counts_from_the_new_places(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (rig, _receipts) = rig(cx, view, "quick-turn");
    at_once(&rig, cx, &[Action::SplitRight]);
    rig.until(cx, "two panes", |live| {
        live.status.contains("2 pane(s) · active 2")
    });
    rig.view.update(cx, |this, _| {
        assert!(this.run_action(Action::FocusUp).is_err(), "side by side");
        this.try_core_command(Command::Orientation)
            .unwrap_or_else(|e| panic!("turn: {e}"));
        this.run_action(Action::FocusUp)
            .unwrap_or_else(|e| panic!("up: {e}"));
    });
    rig.until(cx, "the first, above", |live| {
        live.status.contains("2 pane(s) · active 1")
    });
    rig.stop(cx);
    let _ = std::fs::remove_dir_all(&rig.root);
}

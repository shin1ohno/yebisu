use super::*;

#[gpui::test]
fn first_run_opens_add_host_sheet_over_empty_frame(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            // Until the saved hosts load, the frame is drawn without a sheet:
            // a returning user must not see Add host flash up.
            assert!(!this.setup.loaded);
            assert!(this.render_first_run(window, cx).is_some());
            assert!(this.render_hosts_sheet(window, cx).is_none());
            assert!(!this.shell.hosts_sheet.visible());
            // Zero hosts after the load: the frame plus the Add host sheet.
            this.setup.loaded = true;
            assert!(this.setup.hosts.is_empty());
            assert!(this.render_first_run(window, cx).is_some());
            let session = this.shell.hosts_sheet.add.as_ref();
            assert_eq!(session.map(|s| s.mode), Some(SheetMode::Add));
            assert!(this.render_hosts_sheet(window, cx).is_some());
            // The auto-open happens once: Cancel leaves the empty frame.
            this.hosts_close(cx);
            assert!(this.render_first_run(window, cx).is_some());
            assert!(this.render_hosts_sheet(window, cx).is_none());
            // With a terminal open there is no first-run frame.
            this.terminal.open = true;
            assert!(this.render_first_run(window, cx).is_none());
        });
    });
}

#[gpui::test]
fn first_run_sheet_closes_when_a_terminal_opens(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.setup.loaded = true;
            assert!(this.render_first_run(window, cx).is_some());
            assert!(this.render_hosts_sheet(window, cx).is_some());
            // A host connects behind the sheet: it must not cover the terminal.
            this.terminal.open = true;
            assert!(this.render_hosts_sheet(window, cx).is_none());
            assert!(!this.shell.hosts_sheet.visible());
            // The footer Hosts sheet over a terminal does stay.
            assert!(this.open_hosts(cx));
            assert!(this.render_hosts_sheet(window, cx).is_some());
            // The terminal closes again: the first-run frame offers the sheet.
            this.hosts_close(cx);
            this.terminal.open = false;
            assert!(this.render_first_run(window, cx).is_some());
            assert!(this.shell.hosts_sheet.visible());
        });
    });
}

#[test]
fn saved_hosts_open_the_list_instead_of_add_host() {
    let mut state = HostsSheetState::default();
    assert!(!state.auto_open(false, 0), "waits for the load");
    assert!(state.add.is_none() && !state.list_open);
    assert!(state.auto_open(true, 2));
    assert!(state.list_open && state.add.is_none());
    assert!(!state.auto_open(true, 2), "only once");
}

#[test]
fn zero_hosts_open_add_host_once() {
    let mut state = HostsSheetState::default();
    assert!(state.auto_open(true, 0));
    assert_eq!(state.add.as_ref().map(|s| s.mode), Some(SheetMode::Add));
    state.close();
    assert!(!state.auto_open(true, 0));
    assert!(!state.visible());
}

/// Draws the window as the app does.
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn issue_796_escape_closes_add_host_and_it_stays_closed_on_the_next_launch(
    cx: &mut TestAppContext,
) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/first-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let launch = |cx: &mut VisualTestContext, view: &Entity<Smoke>| {
        view.update(cx, |this, cx| {
            this.open_first_run(root.clone(), cx);
            this.setup.loaded = true;
            cx.notify();
        });
        draw(cx);
    };
    {
        let (view, cx) = window(cx);
        launch(cx, &view);
        assert!(view.read_with(cx, |this, _| this.shell.hosts_sheet.visible()));
        draw(cx);
        let name = cx
            .debug_bounds("host-name-field")
            .unwrap_or_else(|| panic!("no Name field"));
        cx.simulate_click(name.center(), gpui::Modifiers::default());
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |this, _| {
            assert!(
                !this.shell.hosts_sheet.visible(),
                "Escape left the sheet open"
            );
        });
        draw(cx);
    }
    let (view, cx) = window(cx);
    launch(cx, &view);
    view.read_with(cx, |this, _| {
        assert!(!this.shell.hosts_sheet.visible(), "the sheet came back");
    });
    let add = cx
        .debug_bounds("first-run-add-host")
        .unwrap_or_else(|| panic!("no Add host button on the empty frame"));
    // Asked for, it opens as before.
    cx.simulate_click(add.center(), gpui::Modifiers::default());
    view.read_with(cx, |this, _| assert!(this.shell.hosts_sheet.visible()));
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui::test]
fn issue_796_escape_leaves_a_job_and_a_composition_alone(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.setup.busy = true;
        cx.notify();
    });
    draw(cx);
    let visible =
        |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.shell.hosts_sheet.visible());
    cx.simulate_keystrokes("escape");
    assert!(visible(cx), "closed over a running job");
    view.update(cx, |this, _| {
        this.setup.busy = false;
        this.setup_input.replace(None, "か", true, None);
    });
    cx.simulate_keystrokes("escape");
    assert!(visible(cx), "closed over a composition");
    view.update(cx, |this, _| this.setup_input.marked = None);
    cx.simulate_keystrokes("escape");
    assert!(!visible(cx));
}

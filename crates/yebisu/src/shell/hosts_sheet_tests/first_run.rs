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

fn unreadable() -> crate::Error {
    crate::Error::Storage(std::io::Error::other("unsupported saved hosts version"))
}

fn answer(view: &Entity<Smoke>, cx: &mut VisualTestContext, reply: crate::Result<Reply>) {
    view.update(cx, |this, cx| {
        this.setup.busy = true;
        this.setup.loading = true;
        this.apply_setup_result(reply);
        cx.notify();
    });
    cx.run_until_parked();
}

fn hosts(targets: &[&str]) -> crate::Result<Reply> {
    let saved = crate::hosts::SavedHosts {
        targets: targets.iter().map(|t| (*t).to_owned()).collect(),
        ..Default::default()
    };
    Ok(Reply::Hosts(saved, String::new()))
}

/// App Store review 8940043369: after an update the app looked newly
/// installed. A hosts file that cannot be read says so and offers Retry; it
/// is never shown as "no hosts" or as a first run.
#[gpui::test]
fn review_8940043369_unreadable_hosts_do_not_look_like_a_new_install(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    answer(&view, cx, Err(unreadable()));
    let sheet = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let sheet = &this.shell.hosts_sheet;
            (sheet.add.is_some(), sheet.list_open)
        })
    };
    assert_eq!(sheet(&view, cx), (false, true), "Add host opened by itself");
    assert!(cx.debug_bounds("hosts-none").is_none(), "No hosts yet.");
    assert!(cx.debug_bounds("hosts-load-failed").is_some());
    let status = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.setup.status.clone())
    };
    let before = status(&view, cx);
    assert!(before.contains("unsupported saved hosts version"));
    // Retry reads the file again; it fails once more and nothing changes.
    let retry = cx
        .debug_bounds("hosts-retry")
        .unwrap_or_else(|| panic!("no Retry"));
    cx.simulate_click(retry.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_ne!(status(&view, cx), before, "Retry read nothing");
    assert_eq!(sheet(&view, cx), (false, true));
    assert!(cx.debug_bounds("hosts-load-failed").is_some());
    // The file is readable again: its hosts are listed.
    answer(&view, cx, hosts(&["a@one.invalid", "b@two.invalid"]));
    assert_eq!(sheet(&view, cx), (false, true));
    assert!(cx.debug_bounds("hosts-load-failed").is_none());
    assert_eq!(view.read_with(cx, |this, _| this.setup.hosts.len()), 2);
}

/// The control: a file that was read and lists nothing is a first run, also
/// when the first try to read it failed.
#[gpui::test]
fn review_8940043369_a_readable_empty_list_is_still_a_first_run(cx: &mut TestAppContext) {
    for failed_first in [false, true] {
        let (view, cx) = window(cx);
        if failed_first {
            answer(&view, cx, Err(unreadable()));
        }
        answer(&view, cx, hosts(&[]));
        let mode = view.read_with(cx, |this, _| {
            let add = this.shell.hosts_sheet.add.as_ref();
            add.map(|session| session.mode)
        });
        assert_eq!(mode, Some(SheetMode::Add), "failed first: {failed_first}");
    }
}

/// Draws the window as the app does.
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

/// Store reviews 12008330417 and 7318471030: no account stands before the
/// first host. The first window the app draws after its launch takes the
/// address, with nothing to answer before it.
#[gpui::test]
fn review_12008330417_the_first_window_takes_an_address(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    answer(&view, cx, hosts(&[]));
    view.update(cx, |_, cx| cx.notify());
    draw(cx);
    let field = cx
        .debug_bounds("target-field")
        .unwrap_or_else(|| panic!("something stands before the address"));
    cx.simulate_click(field.center(), gpui::Modifiers::default());
    cx.simulate_input("me@mini.example");
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup_input.text, "me@mini.example");
    });
    draw(cx);
    assert!(
        cx.debug_bounds("hosts-add-connect").is_some(),
        "the address leads to no connection"
    );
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
    // The Name field has its own composition.
    draw(cx);
    let name = cx
        .debug_bounds("host-name-field")
        .unwrap_or_else(|| panic!("no Name field"));
    cx.simulate_click(name.center(), gpui::Modifiers::default());
    let compose = |cx: &mut VisualTestContext, text: &str| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let sheet = &this.shell.hosts_sheet;
                let field = sheet.name.clone().unwrap_or_else(|| panic!("no field"));
                field.update(cx, |field, cx| {
                    gpui::EntityInputHandler::replace_and_mark_text_in_range(
                        field, None, text, None, window, cx,
                    );
                });
            });
        });
    };
    compose(cx, "か");
    cx.simulate_keystrokes("escape");
    assert!(visible(cx), "closed over a composition in Name");
    compose(cx, "");
    cx.simulate_keystrokes("escape");
    assert!(!visible(cx));
}

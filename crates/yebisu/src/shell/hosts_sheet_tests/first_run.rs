use super::*;
use crate::{input_port::tests::support::Desk, mock_peer};
use gpui::EntityInputHandler as _;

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

/// A terminal opens behind the sheet, which goes with the next frame. What is
/// typed until then is the terminal's: the cursor is drawn there.
#[gpui::test]
fn what_is_typed_as_a_terminal_opens_is_not_the_sheets(cx: &mut TestAppContext) {
    for list in [false, true] {
        let (view, cx) = window(cx);
        let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
        let mut desk = Desk::new(view, cx, wire);
        desk.update(|this, _, _| {
            this.setup.loaded = true;
            if list {
                this.shell.hosts_sheet.auto_opened = true;
                this.shell.hosts_sheet.open_list();
            }
        });
        desk.frames();
        desk.update(|this, window, cx| {
            assert!(!this.terminal_has_keys(), "fixture: the sheet is open");
            this.select_host("sandbox");
            assert!(this.shell.hosts_sheet.visible(), "no frame since");
            this.replace_text_in_range(None, "first", window, cx);
            assert!(this.typing_waits(), "the sheet took it");
        });
        desk.install(client);
        desk.fit();
        desk.wait_for_sizes(1, 2);
        desk.press("a");
        assert_eq!(desk.received(), ["w1:p1:first", "w1:p1:a"], "list={list}");
        assert_eq!(desk.update(|this, _, _| this.host_text().to_owned()), "");
        assert_eq!(desk.notice(), None);
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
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

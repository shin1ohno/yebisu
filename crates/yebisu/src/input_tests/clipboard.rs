//! #1333: every text field takes the terminal's copy, cut and paste keys,
//! through the window's own key dispatch, and none of them reaches the
//! terminal behind the field. The settings file path field, which no test
//! can show over a terminal, has its own copy of this test
//! (`p15_settings_view/field_clipboard_tests.rs`).
use crate::{
    app::Smoke,
    palette::tests::support::{Wire, connected},
    shell::add_host::SheetMode,
};
use gpui::{ClipboardItem, Context, Entity, Modifiers, TestAppContext, VisualTestContext, Window};
use sheprd_client::protocol::ClientMessage;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const HOST: &str = "me@clipboard-host";

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// Types a character, pastes `pasted` and types another; then copies
/// all, and cuts all.
fn use_clipboard(cx: &mut VisualTestContext, field: &str, typed: &str, pasted: &str) {
    let (first, last) = typed.split_at(1);
    let whole = format!("{first}{pasted}{last}");
    cx.run_until_parked();
    cx.simulate_input(first);
    cx.write_to_clipboard(ClipboardItem::new_string(pasted.into()));
    cx.simulate_keystrokes("cmd-v");
    cx.simulate_input(last);
    cx.simulate_keystrokes("cmd-a cmd-c");
    assert_eq!(clipboard(cx), Some(whole.clone()), "{field}: paste, copy");
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    cx.simulate_keystrokes("cmd-a cmd-x");
    assert_eq!(clipboard(cx), Some(whole), "{field}: cut");
    // Nothing is left to copy.
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    cx.simulate_keystrokes("cmd-a cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some("old"), "{field}: not cut");
    // What is left after the cut is only what is typed now.
    cx.simulate_input(first);
    cx.simulate_keystrokes("cmd-a cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some(first), "{field}: cut text");
}

fn untouched(wire: &Wire, field: &str) {
    let Wire::Legacy(wire) = wire else {
        panic!("a Herdr 1 wire");
    };
    for message in wire.try_iter() {
        assert!(
            !matches!(message, ClientMessage::ClientShellPaneInput { .. }),
            "{field}: the terminal received {message:?}"
        );
    }
}

fn act(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    open: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>),
) {
    cx.update(|window, cx| view.update(cx, |this, cx| open(this, window, cx)));
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1333_the_port_field_copies_cuts_and_pastes_with_command_keys(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, |this, window, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.shell.forward_sheet.scan = Some(Arc::new(|_, _| Ok(Vec::new())));
        this.open_forward_sheet(HOST.into(), window, cx);
        assert!(this.forward_sheet_open());
    });
    use_clipboard(cx, "port", "51", "7");
    untouched(&wire, "port");
}

#[gpui::test]
fn issue_1333_search_fields_copy_cut_and_paste_with_command_keys(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, |this, window, cx| {
        assert!(this.toggle_palette(window, cx).is_ok());
    });
    use_clipboard(cx, "palette", "ab", "P");
    untouched(&wire, "palette");
    // The find bar opens only over a host that offers search.
    let (client, wire) = crate::find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("search-host");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        crate::find_view::available(&this.terminal)
    }) {
        assert!(Instant::now() < deadline, "no terminal to search");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    act(&view, cx, |this, window, cx| {
        this.open_find(window, cx);
        assert!(this.find.is_some(), "{}", this.terminal.live.status);
    });
    use_clipboard(cx, "find", "ab", "P");
    untouched(&Wire::Legacy(wire), "find");
}

#[gpui::test]
fn issue_1333_host_fields_copy_cut_and_paste_with_command_keys(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, |this, _, cx| {
        this.hosts_open_add(SheetMode::Add, "", cx);
    });
    for field in ["host-name-field", "host-options-field"] {
        let bounds = cx
            .debug_bounds(field)
            .unwrap_or_else(|| panic!("{field} is not drawn"));
        cx.simulate_click(bounds.center(), Modifiers::none());
        use_clipboard(cx, field, "ab", "P");
    }
    untouched(&wire, "host fields");
}

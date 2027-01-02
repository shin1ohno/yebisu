//! Faults of the past that the app around the core can have again
//! (crates/yebisu-input-lab/past-faults.json, layer "app"). Others have
//! their test beside what they are about; scripts/input-app-mutations.py
//! puts each one back.
use super::support::{Desk, herdr_2, popup, press_keys, terminal, terminal_on, typed_until_ctrl_e};
use crate::{
    edit_menu::EditAction,
    input_port::{Surface, world::field},
    shell::add_host::SheetMode,
};
use gpui::{ClipboardItem, EntityInputHandler as _, TestAppContext, px, size};

fn w1(events: &[&str]) -> Vec<String> {
    events.iter().map(|e| format!("w1:p1:{e}")).collect()
}

/// A terminal of a host that can search.
pub(super) fn searchable(cx: &mut TestAppContext) -> Desk<'_> {
    let (client, wire) = crate::find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
    let mut desk = terminal_on(cx, client, wire);
    desk.wait_for_sizes(1, 1);
    desk
}

/// Opens `surface` the way its button does.
pub(super) fn open(desk: &mut Desk<'_>, surface: Surface) {
    desk.update(|this, window, cx| match surface {
        Surface::Find => this.open_find(window, cx),
        Surface::Search => {
            let anchor = this.search_anchor(gpui::point(px(1.), px(1.)));
            this.open_sidebar_search(anchor, window, cx);
        }
        Surface::Palette => {
            this.toggle_palette(window, cx)
                .unwrap_or_else(|e| panic!("palette: {e}"));
        }
        Surface::Hosts => drop(this.open_hosts(cx)),
        Surface::AddHost => {
            this.setup.busy = false;
            this.open_hosts(cx);
            this.hosts_open_add(SheetMode::Add, "", cx);
            this.setup.busy = false;
        }
        Surface::Forward => {
            this.setup.hosts = vec!["sandbox".into()];
            this.open_forward_sheet("sandbox".into(), window, cx);
        }
        Surface::NewSpace => this.open_new_space(cx),
        Surface::Settings => this.begin_settings_modal(window, cx),
        other => panic!("no way to open {other:?}"),
    });
}

/// Closes it: with Escape where that does it, and else as its button.
pub(super) fn close(desk: &mut Desk<'_>, surface: Surface) {
    desk.press("escape");
    desk.update(|this, window, cx| match surface {
        Surface::Settings => this.end_settings_modal(window, cx),
        Surface::Hosts | Surface::AddHost => this.hosts_close(cx),
        Surface::Forward => this.close_forward_sheet(window, cx),
        _ => {}
    });
    assert_eq!(desk.update(|this, _, _| this.top_surface()), None);
}

/// Each surface that can cover a terminal, and what it draws.
const DRAWN: [(Surface, &str); 8] = [
    (Surface::Find, "terminal-search-field"),
    (Surface::Search, "search-field"),
    (Surface::Palette, "palette-field"),
    (Surface::Hosts, "hosts-panel"),
    (Surface::AddHost, "target-field"),
    (Surface::Forward, "forward-port-field"),
    (Surface::NewSpace, "new-space-cancel-0"),
    (Surface::Settings, "settings-panel"),
];

/// F10 (part 2), F36 and F55: the palette was open where nothing drew it, and
/// took what was typed.
#[gpui::test]
fn every_layer_is_drawn(cx: &mut TestAppContext) {
    for core in [false, true] {
        let mut desk = if core { herdr_2(cx).0 } else { searchable(cx) };
        for width in [1376., 820., 420.] {
            desk.cx.simulate_resize(size(px(width), px(1000.)));
            desk.frames();
            for (surface, element) in DRAWN {
                if core && surface == Surface::Find {
                    continue; // Herdr 2 has no search
                }
                open(&mut desk, surface);
                let what = format!("{surface:?} on Herdr {}, {width} wide", 1 + u8::from(core));
                let world = desk.update(|this, _, _| this.top_surface());
                assert_eq!(world, Some(surface), "{what}");
                assert!(desk.cx.debug_bounds(element).is_some(), "{what}: not drawn");
                close(&mut desk, surface);
            }
        }
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// F07: with Command as Ctrl the Edit menu's Paste arrived as Ctrl-V.
#[gpui::test]
fn the_menus_paste_is_no_key(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.cx
        .write_to_clipboard(ClipboardItem::new_string("pasted".into()));
    desk.update(|this, window, cx| {
        this.terminal.input.options.command_control = true;
        this.actions.terminal_priority = true;
        this.native_menu_action(EditAction::Paste, None, window, cx);
        this.native_menu_action(EditAction::Copy, None, window, cx);
    });
    desk.until("the paste", |this| this.input_port.pastes.running == 0);
    assert_eq!(desk.received(), w1(&["[pasted]"]));
}

/// F09: a paste into a Herdr 2 terminal was dropped without a word.
#[gpui::test]
fn a_paste_reaches_herdr_2_before_what_follows(cx: &mut TestAppContext) {
    let (mut desk, _host, wire) = herdr_2(cx);
    desk.cx
        .write_to_clipboard(ClipboardItem::new_string("pasted".into()));
    desk.update(|this, _, cx| this.start_paste(false, cx));
    desk.press("k");
    desk.press("ctrl-e");
    assert_eq!(typed_until_ctrl_e(&wire), "pastedk");
}

/// F11: Copy and Paste were offered only while a text keyboard was up.
#[gpui::test]
fn the_edit_menu_follows_the_cursor_and_not_the_keyboard(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    for hardware in [false, true] {
        desk.update(|this, window, _| {
            this.shell.fit.hardware_keyboard_attached = hardware;
            window.dismiss_virtual_keyboard();
        });
        desk.frames();
        let edits = desk.update(|this, _, _| this.native_edit_availability());
        assert!(edits.is_some_and(|e| e.paste && !e.copy), "{edits:?}");
    }
    desk.update(|this, _, _| this.toggle_selection());
    desk.click_terminal();
    let edits = desk.update(|this, _, _| this.native_edit_availability());
    assert!(edits.is_some_and(|e| e.paste && e.copy), "{edits:?}");
}

/// F12: Paste stayed refused after one was given up, until something else
/// happened at the terminal.
#[gpui::test]
fn a_paste_given_up_is_offered_again(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let broken = gpui::Image::from_bytes(gpui::ImageFormat::Png, b"no image".to_vec());
    desk.cx
        .write_to_clipboard(ClipboardItem::new_image(&broken));
    let gate = desk
        .cx
        .executor()
        .timer(std::time::Duration::from_millis(500));
    desk.update(|this, _, cx| {
        // The last of the four there may be at once.
        this.input_port.pastes.running = 3;
        this.input_port.pastes.completion_gate = Some(gate);
        this.start_paste(false, cx);
    });
    let offered = |desk: &mut Desk<'_>| {
        let edits = desk.update(|this, _, _| this.native_edit_availability());
        edits.is_some_and(|edits| edits.paste)
    };
    assert!(!offered(&mut desk), "four pastes run");
    desk.press("k");
    let drawn = desk.update(|this, _, _| this.input_port.frames);
    desk.cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(500));
    desk.cx.run_until_parked();
    let now = desk.update(|this, _, _| this.input_port.frames);
    assert!(now > drawn, "the menu is not told");
    assert!(offered(&mut desk));
    assert!(desk.notice().is_some(), "nobody was told");
    assert_eq!(desk.received(), w1(&["k"]));
}

/// F17: over a field the Edit menu had the terminal's commands, and Cut did
/// nothing.
#[gpui::test]
fn a_field_has_its_own_edit_commands(cx: &mut TestAppContext) {
    let mut desk = searchable(cx);
    for surface in [
        Surface::Find,
        Surface::Search,
        Surface::Palette,
        Surface::AddHost,
        Surface::Forward,
    ] {
        open(&mut desk, surface);
        desk.insert("2222");
        let edits = desk.update(|this, _, _| this.native_edit_availability());
        assert!(edits.is_none(), "{surface:?}: the terminal's");
        press_keys(&desk.view, desk.cx, "cmd-a cmd-x");
        let cut = desk.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(cut.as_deref(), Some("2222"), "{surface:?}");
        let left = desk.update(|this, window, cx| this.text_length_utf16(window, cx));
        assert_eq!(left, Some(0), "{surface:?}");
        close(&mut desk, surface);
    }
    assert_eq!(desk.received(), [""; 0]);
}

/// F19: UIKit's word that it is quiet was lost when it came while the app was
/// being changed, and nothing typed went out after it.
#[gpui::test]
fn a_wait_asked_for_without_the_window_ends(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("か");
    desk.uikit_holds("か");
    // As a poll does: no window at hand.
    desk.view.update(desk.cx, |this, cx| {
        this.open_hosts(cx);
        this.sync_input(None, cx);
    });
    desk.cx.run_until_parked();
    desk.update(|this, _, cx| this.hosts_close(cx));
    desk.press("a");
    assert!(desk.update(|this, _, _| this.input_port.core.is_idle()));
    assert_eq!(desk.received(), w1(&["か", "a"]));
}

/// F20: the first letter behind the key that closed a surface went to the
/// field that was gone. Both keys come before the next frame.
#[gpui::test]
fn a_letter_right_behind_the_close_reaches_the_terminal(cx: &mut TestAppContext) {
    let mut desk = searchable(cx);
    for surface in [Surface::Find, Surface::Palette, Surface::Search] {
        open(&mut desk, surface);
        press_keys(&desk.view, desk.cx, "q");
        let view = desk.view.clone();
        desk.cx.update(|window, cx| {
            for key in ["escape", "k"] {
                let keystroke = gpui::Keystroke::parse(key)
                    .unwrap_or_else(|e| panic!("{key}: {e}"))
                    .with_simulated_ime();
                window.dispatch_keystroke(keystroke, cx);
            }
            assert_eq!(view.read(cx).top_surface(), None, "{surface:?}");
        });
        desk.cx.run_until_parked();
        assert_eq!(desk.received(), w1(&["k"]), "{surface:?}");
    }
}

/// F21: UIKit asks whether text is taken with the next frame, and none came.
#[gpui::test]
fn a_new_answer_to_uikit_asks_for_a_frame(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    for gone in [true, false] {
        desk.frames();
        let drawn = desk.update(|this, _, _| this.input_port.frames);
        // Nothing else asks for a frame here.
        desk.view.update(desk.cx, |this, cx| {
            this.terminal.reconnect.suspended = gone;
            this.sync_input(None, cx);
        });
        desk.cx.run_until_parked();
        let now = desk.update(|this, _, _| this.input_port.frames);
        assert!(now > drawn, "no frame after the terminal went: {gone}");
        assert_eq!(desk.accepts(), !gone);
    }
}

/// F23: letters waited for a busy reader, and a later request passed them.
#[gpui::test]
fn a_request_stays_behind_the_letters_typed_before_it(cx: &mut TestAppContext) {
    use sheprd_client::protocol::ClientMessage;
    let mut desk = terminal(cx);
    let inbox = desk.update(|this, _, _| this.terminal.link.inbox.clone());
    let reader = inbox
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    desk.insert("typed");
    drop(reader);
    desk.update(|this, _, _| {
        this.run_action(sheprd_commands::Command::Zoom)
            .unwrap_or_else(|e| panic!("zoom: {e}"));
    });
    let mut order = Vec::new();
    while order.len() < 2 {
        let message = desk.wire.recv_timeout(std::time::Duration::from_secs(5));
        match message.unwrap_or_else(|e| panic!("after {order:?}: {e}")) {
            ClientMessage::ClientShellPaneInput { .. } => order.push("typed"),
            other if format!("{other:?}").contains("pane.zoom") => order.push("request"),
            _ => {}
        }
    }
    assert_eq!(order, ["typed", "request"]);
}

/// F29: what the window says of a selection took a line from the terminal,
/// and the new size ended the selection.
#[gpui::test]
fn a_selection_does_not_resize_the_terminal(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let asked = |desk: &mut Desk<'_>| {
        desk.frames();
        desk.update(|this, _, _| this.terminal.size.map(|size| size.surface_size))
    };
    let before = asked(&mut desk);
    assert!(before.is_some());
    desk.update(|this, _, _| this.toggle_selection());
    desk.click_terminal();
    assert_eq!(asked(&mut desk), before);
    desk.insert("x"); // ends it; a refusal has a text of its own
    desk.update(|this, _, _| this.show_refused(yebisu_input::Why::TerminalGone));
    assert_eq!(asked(&mut desk), before);
}

/// F38 (part 1): the automatic Zoom dropped what waited to be sent.
#[gpui::test]
fn an_action_nobody_asked_for_keeps_what_waits(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    // A paste that is not ready holds back what is typed after it.
    const PASTE: u64 = u64::MAX;
    desk.update(|this, _, cx| {
        let (_, effects) = this.input_port.core.paste(PASTE, false);
        this.carry_out(effects, None, cx);
    });
    desk.press("k");
    desk.update(|this, _, _| {
        this.run_action(sheprd_commands::Command::Zoom)
            .unwrap_or_else(|e| panic!("zoom: {e}"));
    });
    desk.frames();
    desk.update(|this, _, cx| {
        let effects = this.input_port.core.paste_failed(PASTE);
        this.carry_out(effects, None, cx);
    });
    assert_eq!(desk.received(), w1(&["k"]));
}

/// F39: a sidebar that collapsed took its search field along, and the field
/// went on taking what was typed.
#[gpui::test]
fn the_search_stays_drawn_when_the_sidebar_goes(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    open(&mut desk, Surface::Search);
    desk.insert("a");
    desk.update(|this, _, cx| {
        this.toggle_sidebar();
        cx.notify();
    });
    desk.cx.simulate_resize(size(px(820.), px(1000.)));
    desk.frames();
    desk.insert("b");
    assert!(desk.cx.debug_bounds("search-field").is_some(), "not drawn");
    let query = desk.update(|this, _, _| this.sidebar_filter().to_owned());
    assert_eq!(query, "ab");
}

/// F53 (part 1): a field closed by itself when its terminal went, and what
/// the person typed on went elsewhere.
#[gpui::test]
fn a_surface_stays_when_its_terminal_goes(cx: &mut TestAppContext) {
    for surface in [Surface::Find, Surface::Palette, Surface::Search] {
        for end in ["disconnect", "reboot", "pane"] {
            let mut desk = searchable(cx);
            open(&mut desk, surface);
            desk.both(|live| match end {
                "disconnect" => live.apply(sheprd_client::ClientEvent::Disconnected {
                    reason: "test".into(),
                    ssh: None,
                }),
                "reboot" => {
                    if let Some(snapshot) = live.snapshot.as_mut() {
                        std::sync::Arc::make_mut(snapshot).boot_id = "boot-v2".into();
                    }
                }
                _ => popup(live, Some("popup-1")),
            });
            desk.frames();
            desk.insert("k");
            let top = desk.update(|this, _, _| this.top_surface());
            assert_eq!(top, Some(surface), "after {end}");
            desk.view
                .update(desk.cx, |this, _| this.terminal.link.pause());
        }
    }
}

/// F58: a new connection under Add host took the text view from its field.
#[gpui::test]
fn a_reconnect_under_add_host_leaves_its_field_alone(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    open(&mut desk, Surface::AddHost);
    desk.mark("ほ");
    desk.both(|live| {
        live.apply(sheprd_client::ClientEvent::Disconnected {
            reason: "test".into(),
            ssh: None,
        });
    });
    let client = desk.next_peer();
    desk.install(client);
    desk.frames();
    assert!(desk.accepts());
    desk.mark("ほす");
    desk.insert("host");
    assert_eq!(
        desk.update(|this, _, _| this.host_text().to_owned()),
        "host"
    );
    assert_eq!(desk.received(), [""; 0]);
}

/// Zoom and closing another tab are requests as well, and leave the searched
/// terminal where it is. Find closed with them, and the rest of the query
/// went to the shell.
#[gpui::test]
fn find_stays_while_a_request_that_moves_nobody_runs(cx: &mut TestAppContext) {
    let mut desk = searchable(cx);
    desk.both(|live| live.methods.push("pane.zoom".into()));
    open(&mut desk, Surface::Find);
    desk.insert("err");
    desk.update(|this, _, _| {
        this.run_action(sheprd_commands::Command::Zoom)
            .unwrap_or_else(|e| panic!("zoom: {e}"));
        assert!(this.terminal.navigating.is_some());
    });
    desk.update(|this, _, cx| this.poll_find(cx));
    desk.insert("or");
    let query = desk.update(|this, _, _| this.field_text(field::FIND).map(str::to_owned));
    assert_eq!(query.as_deref(), Some("error"));
    assert_eq!(desk.received(), [""; 0]);
}

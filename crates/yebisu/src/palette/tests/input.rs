use crate::palette::{controller::selections, model::Selection};
use gpui::{AppContext, TestAppContext};

#[gpui::test]
fn find_refusal_keeps_field_and_terminal_fifo(cx: &mut TestAppContext) {
    use crate::palette::tests::support::Wire;
    use sheprd_commands::Command;
    use std::time::{Duration, Instant};
    let (view, cx) = cx.add_window_view(|_, cx| crate::app::Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    let Ok((client, received)) = crate::find::peer::connect_quiet(false) else {
        panic!("peer unavailable")
    };
    let wire = Wire::Legacy(received);
    view.update(cx, |this, _| {
        this.select_host("find-refusal");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    cx.update(|window, _| window.activate_window());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        let ready = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.poll_terminal(cx);
                this.terminal.size = None;
                this.refresh_terminal_input();
                crate::find_view::available(&this.terminal) && this.terminal.input.ready
            })
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "Find fixture did not connect");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(
                crate::find_view::available(&this.terminal),
                "cached Find unavailable"
            );
            let inbox = this.terminal.link.inbox.clone();
            let Some(session) = this.actions.palette.session.as_mut() else {
                panic!("palette missing")
            };
            session.selected = Some(Selection::Command(Command::Find));
            let Ok(held) = inbox.try_lock() else {
                panic!("inbox busy")
            };
            this.activate_palette(window, cx);
            assert!(
                this.find.is_none() && this.find_open_retry.is_none(),
                "busy retry escaped palette"
            );
            assert!(this.actions.palette.is_open(), "busy Find hid the palette");
            drop(held);
            let Ok(mut live) = inbox.try_lock() else {
                panic!("inbox busy")
            };
            let methods = live.methods.clone();
            live.methods.clear();
            drop(live);
            this.activate_palette(window, cx);
            let Ok(mut live) = inbox.try_lock() else {
                panic!("inbox busy after refusal")
            };
            live.methods = methods;
            assert!(this.find.is_none());
            assert!(this.find_open_retry.is_none());
            assert!(
                this.actions.palette.is_open(),
                "Find refusal hid the input field"
            );
        });
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("action-palette").is_some());
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        assert_eq!(state["field_focused"], true, "{state}");
        assert_eq!(state["session"], state["painted_session"], "{state}");
    });
    cx.simulate_input("private-find-query");
    view.update(cx, |this, _| this.terminal.size = None);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.update(cx, |this, _| {
        this.terminal.size = None;
        this.refresh_terminal_input();
    });
    cx.update(|window, cx| {
        let this = view.read(cx);
        assert!(
            this.terminal_focus.is_focused(window),
            "terminal focus missing"
        );
        assert!(
            this.terminal.input.ready,
            "terminal not ready: connected={} navigation={}",
            this.terminal.live.connected,
            this.terminal.navigating.is_some()
        );
    });
    assert!(!wire.observed_contains("private-find-query"));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            use gpui::EntityInputHandler;
            this.controlled_text_retirement();
            this.replace_text_in_range(None, "find-sentinel", window, cx);
            this.replace_text_in_range(None, "find-fifo-fence", window, cx);
        })
    });
    let Wire::Legacy(received) = wire else {
        panic!("wrong peer")
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut text = String::new();
    while Instant::now() < deadline && !text.contains("find-fifo-fence") {
        cx.run_until_parked();
        for message in received.try_iter() {
            if let sheprd_client::protocol::ClientMessage::ClientShellPaneInput { events, .. } =
                message
            {
                for event in events {
                    if let sheprd_client::protocol::ClientPaneInputEvent::TextCommit(value) = event
                    {
                        text.push_str(&value);
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        text, "find-sentinelfind-fifo-fence",
        "incorrect terminal FIFO"
    );
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(
                this.toggle_palette(window, cx).is_ok(),
                "cannot reopen palette"
            );
            let Some(session) = this.actions.palette.session.as_mut() else {
                panic!("palette missing")
            };
            session.selected = Some(Selection::Command(Command::Find));
            this.activate_palette(window, cx);
            assert!(this.find.is_some(), "valid Find successor missing");
            assert!(
                !this.actions.palette.is_open(),
                "palette survived successful Find"
            );
        })
    });
}

#[gpui::test]
fn arrows_wrap_and_scroll_selection(cx: &mut TestAppContext) {
    let (view, cx, wire) = super::support::connected(cx, false);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    let (first, last) = view.read_with(cx, |this, _| {
        let rows = this.palette_catalog();
        let choices = selections(&rows, "");
        let Some(first) = choices.first().copied() else {
            panic!("no palette rows")
        };
        let Some(last) = choices.last().copied() else {
            panic!("no palette rows")
        };
        (first, last)
    });
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    let selected = view.read_with(cx, |this, _| {
        this.actions
            .palette
            .session
            .as_ref()
            .and_then(|session| session.selected)
    });
    assert_eq!(selected, Some(last), "up did not wrap");
    view.read_with(cx, |this, _| {
        let Some(session) = this.actions.palette.session.as_ref() else {
            panic!("missing session")
        };
        assert!(
            session.scroll.offset().y < gpui::px(0.),
            "selection was not scrolled into view"
        );
    });
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        let Some(rect) = state["selected_bounds"].as_array() else {
            panic!("selection not painted: {state}")
        };
        let Some(panel) = state["panel_bounds"].as_array() else {
            panic!("panel not painted: {state}")
        };
        let (Some(y), Some(height), Some(panel_y), Some(panel_height)) = (
            rect[1].as_f64(),
            rect[3].as_f64(),
            panel[1].as_f64(),
            panel[3].as_f64(),
        ) else {
            panic!("invalid bounds: {state}")
        };
        assert!(
            y >= panel_y && y + height <= panel_y + panel_height,
            "selection escaped panel: {state}"
        );
    });
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let selected = view.read_with(cx, |this, _| {
        this.actions
            .palette
            .session
            .as_ref()
            .and_then(|session| session.selected)
    });
    assert_eq!(selected, Some(first), "down did not wrap");
    assert!(matches!(selected, Some(Selection::Command(_))));
    cx.simulate_input("no-such-palette-command-817");
    cx.run_until_parked();
    cx.simulate_keystrokes("up down enter");
    cx.run_until_parked();
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        assert_eq!(state["matching"], 0, "{state}");
        assert!(state["selected_id"].is_null(), "{state}");
        assert_eq!(state["activation_count"], 0, "{state}");
        assert_eq!(state["open"], true, "{state}");
    });
    assert!(!wire.observed_contains("no-such-palette-command-817"));
    assert!(!wire.observed_contains("palette-only-query"));
}

#[gpui::test]
fn return_runs_local_command_once_and_closes(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        let before = view.read_with(cx, |this, _| this.actions.board_hidden);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("Toggle Sidebar");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let qa = view.read(cx).palette_qa(window);
            assert_eq!(qa["selected_id"], "toggle_sidebar", "{qa}");
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("action-palette").is_none());
        cx.update(|window, cx| {
            let this = view.read(cx);
            assert_ne!(this.actions.board_hidden, before);
            let qa = this.palette_qa(window);
            assert_eq!(qa["activation_count"], 1, "{qa}");
            assert_eq!(qa["last_activation"], "toggle_sidebar", "{qa}");
        });
        assert!(!wire.observed_contains("Toggle Sidebar"));
    }
}

#[gpui::test]
fn marked_keys_do_not_activate_or_leak(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        let field = view.read_with(cx, |this, _| {
            let Some(session) = this.actions.palette.session.as_ref() else {
                panic!("missing palette")
            };
            session.field.clone()
        });
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "New Tab", None, window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(view.read(cx).palette_qa(window)["selected_id"], "new_tab");
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = view.read(cx).palette_qa(window);
            assert_eq!(state["open"], true, "{state}");
            assert_eq!(state["activation_count"], 0, "{state}");
            assert!(state["marked_len"].as_u64().is_some_and(|len| len > 0));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = view.read(cx).palette_qa(window);
            assert_eq!(
                state["open"], true,
                "first Escape must cancel composition: {state}"
            );
            assert_eq!(state["marked_len"], 0);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("action-palette").is_none());
        assert!(!wire.observed_contains("New Tab"));
    }
}

#[gpui::test]
fn settings_footer_transfers_focus_to_input_page(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("palette-only-query");
        cx.run_until_parked();
        let Some(settings) = cx.debug_bounds("palette-settings") else {
            panic!("palette Settings control not painted")
        };
        assert!(settings.size.height >= gpui::px(44.));
        cx.simulate_click(settings.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert!(this.settings_modal);
            assert_eq!(this.settings_page, crate::settings_pages::Page::Input);
            assert!(!this.actions.palette.is_open());
            assert_eq!(this.actions.palette.last_close, Some("settings"));
        });
        let Some(close) = cx.debug_bounds("settings-close") else {
            panic!("Settings close control not painted")
        };
        cx.simulate_click(close.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, cx| {
            let this = view.read(cx);
            assert!(!this.settings_modal);
            assert!(
                this.terminal_focus.is_focused(window),
                "terminal focus not restored"
            );
        });
        super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
    }
}

#[gpui::test]
fn escape_restores_terminal_for_a_fresh_input(cx: &mut TestAppContext) {
    use crate::palette::tests::support::Wire;
    use gpui::{KeyDownEvent, KeyUpEvent, Keystroke};
    use sheprd_client::protocol::{ClientKeyCode, ClientMessage, ClientPaneInputEvent};
    use std::time::{Duration, Instant};
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("private-palette-query");
        cx.run_until_parked();
        let Ok(key) = Keystroke::parse("escape") else {
            panic!("invalid Escape key")
        };
        cx.simulate_event(KeyDownEvent {
            keystroke: key.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("action-palette").is_none());
        cx.simulate_event(KeyDownEvent {
            keystroke: key.clone(),
            is_held: true,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke: key });
        cx.update(|window, cx| assert!(view.read(cx).terminal_focus.is_focused(window)));
        // Host GPUI has no UIKit retirement adapter. Exercise its controlled
        // acknowledgement boundary before sending the fresh platform input.
        view.update(cx, |this, _| this.controlled_text_retirement());
        cx.run_until_parked();
        cx.simulate_input("fresh-after-escape");
        // As `assert_fresh_input` waits: each letter is a write of its own, late
        // on a busy machine; a lost one never comes.
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut received = String::new();
        loop {
            cx.run_until_parked();
            match &wire {
                Wire::Legacy(rx) => {
                    for message in rx.try_iter() {
                        if let ClientMessage::ClientShellPaneInput { events, .. } = message {
                            for event in events {
                                match event {
                                    ClientPaneInputEvent::TextCommit(text) => {
                                        received.push_str(&text)
                                    }
                                    ClientPaneInputEvent::Key {
                                        code: ClientKeyCode::Esc,
                                        ..
                                    } => panic!("Escape leaked to peer"),
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                Wire::Core(rx) => {
                    for (_, bytes) in rx.try_iter() {
                        received.push_str(&String::from_utf8_lossy(&bytes));
                    }
                }
            }
            if received.contains("fresh-after-escape") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "fresh input did not reach peer: {received:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(received.matches("fresh-after-escape").count(), 1);
        assert!(!received.contains("private-palette-query"));
        assert!(
            !received.contains('\u{1b}'),
            "Escape leaked to core: {received:?}"
        );
    }
}

#[gpui::test]
fn settings_footer_summarizes_both_shortcut_styles(cx: &mut TestAppContext) {
    let view = cx.new(crate::app::Smoke::new);
    view.update(cx, |this, _| {
        this.actions.herdr_prefix = false;
        this.terminal.input.options.command_control = false;
        this.actions.terminal_priority = false;
        assert_eq!(
            this.shortcuts_settings_line(),
            "Command key: Local · Shortcut priority: App"
        );
        this.terminal.input.options.command_control = true;
        this.actions.terminal_priority = true;
        assert_eq!(
            this.shortcuts_settings_line(),
            "Command key: Ctrl · Shortcut priority: Terminal"
        );
        this.actions.herdr_prefix = true;
        this.terminal.reconnect.target = "user@pro-dev.home.local".into();
        assert_eq!(
            this.shortcuts_settings_line(),
            "Shortcut style: Herdr prefix · keys from pro-dev's Herdr config"
        );
    });
}

#[gpui::test]
fn return_runs_exactly_once(cx: &mut TestAppContext) {
    use crate::palette::tests::support::Wire;
    use gpui::{KeyDownEvent, KeyUpEvent, Keystroke};
    use sheprd_client::protocol::ClientMessage;
    use std::time::{Duration, Instant};
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        let tabs_before = view.read_with(cx, |this, _| this.core_tabs().len());
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("New Tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(view.read(cx).palette_qa(window)["selected_id"], "new_tab")
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("action-palette").is_none());
        let Ok(key) = Keystroke::parse("enter") else {
            panic!("invalid Return key")
        };
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_key_down(
                    &KeyDownEvent {
                        keystroke: key.clone(),
                        is_held: true,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                this.terminal_key_up(
                    &KeyUpEvent {
                        keystroke: key.clone(),
                    },
                    window,
                    cx,
                );
            })
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        match &wire {
            Wire::Legacy(rx) => {
                let mut found = 0;
                loop {
                    cx.run_until_parked();
                    for message in rx.try_iter() {
                        if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
                            let Ok(value) = serde_json::from_str::<serde_json::Value>(&request)
                            else {
                                panic!("invalid request")
                            };
                            if value["method"] == "tab.create" {
                                found += 1;
                            }
                        }
                    }
                    if found > 0 {
                        break;
                    }
                    assert!(Instant::now() < deadline, "no new-tab request reached peer");
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(found, 1);
            }
            Wire::Core(_) => loop {
                cx.run_until_parked();
                let count = view.update(cx, |this, cx| {
                    this.poll_terminal(cx);
                    this.core_tabs().len()
                });
                if count > tabs_before {
                    assert_eq!(count, tabs_before + 1);
                    break;
                }
                assert!(Instant::now() < deadline, "core did not publish a new tab");
                std::thread::sleep(Duration::from_millis(5));
            },
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let ready = view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.terminal.size = None;
                this.refresh_terminal_input();
                this.terminal.navigating.is_none() && this.terminal.input.ready
            });
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "new-tab destination did not become ready (core={core})"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        super::support::assert_fresh_input(&view, cx, &wire, "New Tab");
    }
}

/// #152: Down goes through every row of a list longer than its panel, and
/// each selected row is painted inside the panel.
#[gpui::test]
fn issue_152_every_row_selected_with_down_is_in_view(cx: &mut TestAppContext) {
    let (view, cx, _wire) = super::support::connected(cx, false);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    let choices = view.read_with(cx, |this, _| selections(&this.palette_catalog(), ""));
    assert!(choices.len() > 20, "a list longer than the panel");
    // Up from the first row is the last one, so the first Down wraps.
    cx.simulate_keystrokes("up");
    let mut scrolled = false;
    for (index, wanted) in choices.iter().enumerate() {
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let this = view.read(cx);
            let Some(session) = this.actions.palette.session.as_ref() else {
                panic!("palette closed")
            };
            assert_eq!(session.selected, Some(*wanted), "row {index}");
            scrolled |= session.scroll.offset().y < gpui::px(0.);
            let list = session.scroll.bounds();
            let state = this.palette_qa(window);
            let edge = |name: &str, at: usize| {
                state[name][at]
                    .as_f64()
                    .unwrap_or_else(|| panic!("row {index}, {name}: {state}"))
            };
            let top = edge("selected_bounds", 1);
            let bottom = top + edge("selected_bounds", 3);
            assert!(
                top >= f64::from(f32::from(list.top())) - 0.5
                    && bottom <= f64::from(f32::from(list.bottom())) + 0.5,
                "row {index} at {top}..{bottom} is outside the list {list:?}"
            );
        });
    }
    assert!(scrolled, "the list never had to scroll");
}

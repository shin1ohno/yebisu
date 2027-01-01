//! Close Tab and Close Terminal ask first (F25, F26), through raw touches on
//! the drawn controls, with what the peer received.
use super::Runs;
use crate::{
    app::Smoke,
    palette::tests::support::{Wire, connected},
};
use gpui::{
    Entity, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext,
    point, px, size,
};
use sheprd_client::protocol::ClientMessage;
use sheprd_commands::Command;
use std::time::{Duration, Instant};

pub(crate) fn bounds(cx: &mut VisualTestContext, id: &str) -> Option<gpui::Bounds<Pixels>> {
    // The selectors of a row carry its id; a test's few stay leaked.
    cx.debug_bounds(Box::leak(id.to_owned().into_boxed_str()))
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

pub(crate) fn tap_at(cx: &mut VisualTestContext, at: Point<Pixels>) {
    // Two taps in a row are two taps, not a double tap.
    cx.executor().advance_clock(Duration::from_secs(1));
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// Draws a few frames, so what is asserted next is what is on screen.
pub(crate) fn draw(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    for _ in 0..3 {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// A finger's tap in the middle of the painted element `id`.
pub(crate) fn tap(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &str) {
    draw(view, cx);
    let at = bounds(cx, id)
        .unwrap_or_else(|| panic!("{id} is not painted"))
        .center();
    tap_at(cx, at);
    draw(view, cx);
}

/// A long press in the middle of the painted element `id`, then the lift.
pub(crate) fn hold(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &str) {
    draw(view, cx);
    let at = bounds(cx, id)
        .unwrap_or_else(|| panic!("{id} is not painted"))
        .center();
    finger(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
    finger(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
    draw(view, cx);
}

/// The closes the peer received since the last call: Herdr 1's requests,
/// Herdr 2's `terminal.kill`s with the address.
pub(crate) fn closes(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire) -> Vec<String> {
    let mut seen = Vec::new();
    // Long enough for a wrong close to arrive.
    let until = Instant::now() + Duration::from_millis(250);
    while Instant::now() < until {
        draw(view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    match wire {
        Wire::Legacy(wire) => {
            for message in wire.try_iter() {
                if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
                    let value: serde_json::Value =
                        serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                    let method = value["method"].as_str().unwrap_or_default();
                    if method.ends_with(".close") {
                        seen.push(format!("{method} {}", value["params"]));
                    }
                }
            }
        }
        Wire::Core(wire) => {
            for (channel, bytes) in wire.try_iter() {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if channel == 0
                    && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
                    && value["method"] == "terminal.kill"
                {
                    seen.push(format!("terminal.kill {}", value["params"]));
                }
            }
        }
    }
    seen
}

fn asked(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    let open = view.read_with(cx, |this, _| this.shell.close.ask.is_some());
    assert_eq!(
        bounds(cx, "close-ask").is_some(),
        open,
        "an open question is on screen"
    );
    open
}

/// The status poll's last list, as Herdr 2 would publish it.
pub(crate) fn list(view: &Entity<Smoke>, cx: &mut VisualTestContext, terminals: &[(&str, &str)]) {
    let terminals = terminals
        .iter()
        .map(|(address, state)| {
            serde_json::from_value(serde_json::json!({
                "address": address,
                "state": if matches!(*state, "ended" | "lost") { "finished" } else { "live" },
                "reason": match *state {
                    "ended" => Some("exited"),
                    "lost" => Some("holder_lost"),
                    _ => None,
                },
                "argv": [if *state == "program" { "vim" } else { "zsh" }],
                "status": (*state == "agent").then(|| serde_json::json!({
                    "app": "claude", "state": "working", "title": format!("agent {address}"),
                })),
            }))
            .unwrap_or_else(|e| panic!("terminal: {e}"))
        })
        .collect::<Vec<sheprd_core_client::wire::Terminal>>();
    view.update(cx, |this, _| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        let mailbox = core.statuses_mailbox();
        let statuses = mailbox.note(Instant::now(), &terminals, ("", ""));
        mailbox.publish(statuses);
    });
}

fn drawn_terminals(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |this, _| {
        this.core_tabs()
            .into_iter()
            .flat_map(|tab| tab.panes)
            .collect()
    })
}

/// F25: the tab's × closes nothing before the answer, on both Herdrs; the
/// answer sends exactly one close, naming the tab.
#[gpui::test]
fn f25_the_tabs_x_asks_and_closes_once(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        closes(&view, cx, &wire);
        tap(&view, cx, "shell-tab-close-0");
        assert!(asked(&view, cx), "core {core}");
        assert_eq!(closes(&view, cx, &wire), [""; 0], "core {core}: asked only");
        let terminals = drawn_terminals(&view, cx);
        tap(&view, cx, "close-ask-confirm");
        assert!(!asked(&view, cx), "core {core}");
        let sent = closes(&view, cx, &wire);
        if core {
            assert_eq!(sent.len(), terminals.len(), "{sent:?}");
            assert!(
                sent[0].contains(&format!("\"{}\"", terminals[0])),
                "{sent:?}"
            );
        } else {
            assert_eq!(sent, [r#"tab.close {"tab_id":"w1:t1"}"#]);
        }
    }
}

/// Cancel, a tap outside and Escape all keep the tab.
#[gpui::test]
fn f25_cancel_outside_and_escape_keep_the_tab(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        closes(&view, cx, &wire);
        for way in ["cancel", "outside", "escape"] {
            tap(&view, cx, "shell-tab-close-0");
            assert!(asked(&view, cx), "core {core} {way}");
            match way {
                "cancel" => tap(&view, cx, "close-ask-cancel"),
                "outside" => {
                    tap_at(cx, point(px(900.), px(700.)));
                    draw(&view, cx);
                }
                _ => {
                    cx.simulate_keystrokes("escape");
                    draw(&view, cx);
                }
            }
            assert!(!asked(&view, cx), "core {core} {way}");
        }
        assert_eq!(closes(&view, cx, &wire), [""; 0], "core {core}");
    }
}

/// While the question is open no key reaches the terminal; Return answers
/// it, a held Return does not, and typing works again afterwards.
#[gpui::test]
fn f25_the_question_holds_the_keys_and_gives_them_back(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        closes(&view, cx, &wire);
        tap(&view, cx, "shell-tab-close-0");
        cx.simulate_keystrokes("x y tab space");
        cx.simulate_input("leak");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap_or_else(|e| panic!("{e}")),
            is_held: true,
            prefer_character_input: false,
        });
        draw(&view, cx);
        assert!(asked(&view, cx), "core {core}: only Return answers");
        let mut typed = String::new();
        wire.drain_text(&mut typed);
        assert!(!typed.contains("leak"), "core {core}: {typed}");
        cx.simulate_keystrokes("escape");
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            draw(&view, cx);
            let back = cx.update(|window, cx| {
                view.update(cx, |this, _| {
                    this.terminal.input.ready
                        && this.terminal_focus.is_focused(window)
                        && !this.terminal.restore_keys
                })
            });
            if back {
                break;
            }
            assert!(Instant::now() < until, "core {core}: keys not back");
            std::thread::sleep(Duration::from_millis(5));
        }
        view.update(cx, |this, _| this.controlled_text_retirement());
        cx.simulate_input("after");
        let until = Instant::now() + Duration::from_secs(5);
        while !typed.contains("after") {
            assert!(Instant::now() < until, "core {core}: {typed:?}");
            draw(&view, cx);
            wire.drain_text(&mut typed);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!typed.contains("leak"), "core {core}: {typed}");
        tap(&view, cx, "shell-tab-close-0");
        cx.simulate_keystrokes("enter");
        assert_eq!(closes(&view, cx, &wire).len(), 1, "core {core}: Return");
    }
}

/// ⌘W, the palette and the … menu all run the command: it asks too, and so
/// does Herdr 1's Close pane.
#[gpui::test]
fn f25_the_close_commands_ask(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        closes(&view, cx, &wire);
        let commands: &[(Command, &str)] = if core {
            &[(Command::CloseTab, "terminal.kill")]
        } else {
            &[
                (Command::ClosePane, r#"pane.close {"pane_id":"w1:p1"}"#),
                (Command::CloseTab, r#"tab.close {"tab_id":"w1:t1"}"#),
            ]
        };
        for (command, sent) in commands {
            view.update(cx, |this, cx| {
                this.terminal.navigating = None;
                this.run_action(*command)
                    .unwrap_or_else(|e| panic!("{command:?}: {e}"));
                cx.notify();
            });
            draw(&view, cx);
            assert!(asked(&view, cx), "{command:?}");
            assert_eq!(closes(&view, cx, &wire), [""; 0], "{command:?}");
            tap(&view, cx, "close-ask-confirm");
            let got = closes(&view, cx, &wire);
            assert_eq!(got.len(), 1, "{command:?}: {got:?}");
            assert!(got[0].starts_with(sent), "{command:?}: {got:?}");
        }
    }
}

/// The question names a connection and terminals: a new connection takes it
/// off the screen, and a tab that got another terminal is refused.
#[gpui::test]
fn f25_a_changed_tab_or_connection_is_not_closed(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    closes(&view, cx, &wire);
    tap(&view, cx, "shell-tab-close-0");
    view.update(cx, |this, _| {
        let ask = this.shell.close.ask.as_mut();
        if let Some(super::What::Tab { terminals, .. }) = ask.map(|ask| &mut ask.what) {
            terminals.push("t99".into());
        }
    });
    tap(&view, cx, "close-ask-confirm");
    let status = view.read_with(cx, |this, _| this.terminal.live.status.clone());
    assert!(status.contains(super::TARGET_CHANGED), "{status}");
    tap(&view, cx, "shell-tab-close-0");
    assert!(asked(&view, cx));
    view.update(cx, |this, cx| {
        this.terminal.link.generation = this.terminal.link.generation.wrapping_add(1);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!asked(&view, cx), "the old connection's question is gone");
    assert_eq!(closes(&view, cx, &wire), [""; 0]);
}

/// A terminal that has ended closes without a question; one the last list
/// does not name still asks.
#[gpui::test]
fn f25_an_ended_terminal_closes_at_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    let terminals = drawn_terminals(&view, cx);
    assert_eq!(terminals.len(), 1, "fixture");
    let id = terminals[0].as_str();
    view.read_with(cx, |this, _| {
        assert_eq!(this.core_runs(&terminals), Runs::Unknown, "no list yet");
    });
    list(&view, cx, &[("t77", "shell")]);
    view.read_with(cx, |this, _| {
        assert_eq!(this.core_runs(&terminals), Runs::Unknown, "not listed");
    });
    list(&view, cx, &[(id, "shell")]);
    tap(&view, cx, "shell-tab-close-0");
    assert!(asked(&view, cx), "an idle shell asks by default");
    tap(&view, cx, "close-ask-cancel");
    list(&view, cx, &[(id, "ended")]);
    closes(&view, cx, &wire);
    tap(&view, cx, "shell-tab-close-0");
    assert!(!asked(&view, cx), "nothing can be lost");
    assert_eq!(closes(&view, cx, &wire).len(), 1);
}

/// Settings › Sidebar can close a plain idle shell at once; a program, an
/// unlisted terminal and every Herdr 1 terminal still ask.
#[gpui::test]
fn f25_the_setting_skips_the_question_for_an_idle_shell_only(cx: &mut TestAppContext) {
    {
        let (view, cx, _wire) = connected(cx, false);
        view.update(cx, |this, _| this.shell.close.shells_at_once = true);
        tap(&view, cx, "shell-tab-close-0");
        assert!(asked(&view, cx), "Herdr 1 never says what runs");
    }
    let (view, cx, wire) = connected(cx, true);
    view.update(cx, |this, _| this.shell.close.shells_at_once = true);
    let id = drawn_terminals(&view, cx).remove(0);
    tap(&view, cx, "shell-tab-close-0");
    assert!(asked(&view, cx), "not listed yet");
    tap(&view, cx, "close-ask-cancel");
    list(&view, cx, &[(&id, "program")]);
    tap(&view, cx, "shell-tab-close-0");
    assert!(asked(&view, cx), "a program runs");
    tap(&view, cx, "close-ask-cancel");
    list(&view, cx, &[(&id, "shell")]);
    closes(&view, cx, &wire);
    tap(&view, cx, "shell-tab-close-0");
    assert!(!asked(&view, cx));
    assert_eq!(closes(&view, cx, &wire).len(), 1);
}

/// In a compact window a long press on a tab of the list opens its menu,
/// and the … menu has Close tab on both Herdrs.
#[gpui::test]
fn f25_compact_closes_a_tab_from_its_menu_and_the_more_menu(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = connected(cx, core);
        cx.simulate_resize(size(px(320.), px(834.)));
        draw(&view, cx);
        closes(&view, cx, &wire);
        tap(&view, cx, "shell-compact-tab-switcher");
        hold(&view, cx, "shell-compact-tab-0");
        tap(&view, cx, "shell-tab-menu-close");
        assert!(asked(&view, cx), "core {core}: the tab's menu");
        tap(&view, cx, "close-ask-cancel");
        tap(&view, cx, "shell-compact-more-actions");
        tap(&view, cx, "shell-overflow-item-Close tab");
        assert!(asked(&view, cx), "core {core}: the … menu");
        assert_eq!(closes(&view, cx, &wire), [""; 0], "core {core}");
        tap(&view, cx, "close-ask-confirm");
        assert_eq!(closes(&view, cx, &wire).len(), 1, "core {core}");
    }
}

#[test]
fn f25_the_question_says_what_ends() {
    let cases = [
        (
            Runs::Programs(1),
            1,
            "A program is running in it and will end.",
        ),
        (
            Runs::Programs(2),
            3,
            "2 programs are running in it and will end.",
        ),
        (
            Runs::Agents(1),
            2,
            "An agent is running in it and will end.",
        ),
        (
            Runs::Agents(0),
            1,
            "Its terminal ends, with anything running in it.",
        ),
        (Runs::Shells, 1, "Its shell ends."),
        (Runs::Shells, 2, "Its 2 shells end."),
    ];
    for (runs, terminals, text) in cases {
        assert_eq!(runs.detail(terminals), text, "{runs:?}");
    }
    assert!(!Runs::Ended.asks(true));
    assert!(Runs::Shells.asks(true) && !Runs::Shells.asks(false));
    for runs in [Runs::Programs(1), Runs::Agents(0), Runs::Unknown] {
        assert!(runs.asks(false), "{runs:?}");
    }
}

/// A drawn Herdr 2 `default` session whose document has the spaces of
/// `two-spaces.json`, every terminal live, and what the peer received.
pub(crate) fn document(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    Wire,
    crate::core_mock::Host,
) {
    use crate::core::herdr_doc_sync::{DocPlan, DocSource};
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|error| panic!("fixture: {error}")),
    );
    let (backend, receipts) = host
        .recorded(false)
        .unwrap_or_else(|error| panic!("Herdr 2 peer: {error}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    view.update(cx, |this, _| {
        this.select_host("pro-dev");
        this.terminal.reconnect.begin("pro-dev".into());
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.core = Some(
            crate::core::Session::start_doc(
                "pro-dev".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
                DocPlan {
                    source: DocSource::Core,
                    period: Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|error| panic!("start: {error}")),
        );
    });
    let until = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.connected && this.doc_names().is_some_and(|doc| doc.spaces.len() == 2)
    }) {
        assert!(Instant::now() < until, "the document was not read");
        std::thread::sleep(Duration::from_millis(5));
    }
    draw(&view, cx);
    (view, cx, Wire::Core(receipts), host)
}

/// Issue 1016: a tab with a shell and a working agent names the program;
/// Cancel leaves both terminals, Close ends both.
#[gpui::test]
fn issue_1016_a_tab_with_a_working_agent_asks_before_it_ends(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    view.update(cx, |this, _| {
        this.run_action(Command::SplitRight)
            .unwrap_or_else(|e| panic!("split: {e}"));
    });
    let until = Instant::now() + Duration::from_secs(10);
    while drawn_terminals(&view, cx).len() < 2 {
        assert!(Instant::now() < until, "no second pane");
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let both = drawn_terminals(&view, cx);
    list(&view, cx, &[(&both[0], "shell"), (&both[1], "agent")]);
    closes(&view, cx, &wire);
    tap(&view, cx, "shell-tab-close-0");
    let detail = view.read_with(cx, |this, _| {
        this.shell.close.ask.as_ref().map(|ask| ask.detail.clone())
    });
    assert_eq!(
        detail.as_deref(),
        Some("A program is running in it and will end.")
    );
    tap(&view, cx, "close-ask-cancel");
    assert_eq!(closes(&view, cx, &wire), [""; 0], "Cancel ends nothing");
    assert_eq!(drawn_terminals(&view, cx), both);
    tap(&view, cx, "shell-tab-close-0");
    tap(&view, cx, "close-ask-confirm");
    let sent = closes(&view, cx, &wire);
    assert_eq!(sent.len(), 2, "{sent:?}");
    for id in &both {
        assert!(sent.iter().any(|kill| kill.contains(&format!("\"{id}\""))));
    }
}

/// An App Store review of a rival: with a long question the button that
/// answers left the screen. Names are cut before a question has them, so the
/// longest one, of a tab that hides panes, keeps its buttons in a small window.
#[gpui::test]
fn review_14982402568_the_longest_question_keeps_its_buttons(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    closes(&view, cx, &wire);
    tap(&view, cx, "shell-tab-close-0");
    let long = "a long name of a tab ".repeat(200);
    view.update(cx, |this, cx| {
        let ask = this.shell.close.ask.as_mut();
        let ask = ask.unwrap_or_else(|| panic!("no question"));
        ask.title = format!("Close tab {}?", super::menu_name(&long));
        let hidden = super::hidden_detail(&vec![long.clone(); 9]);
        let hidden = hidden.unwrap_or_else(|| panic!("no hidden panes"));
        ask.detail = format!("{} {hidden}", ask.detail);
        cx.notify();
    });
    cx.simulate_resize(size(px(375.), px(420.)));
    draw(&view, cx);
    for id in ["close-ask-cancel", "close-ask-confirm"] {
        let button = cx.debug_bounds(id);
        let button = button.unwrap_or_else(|| panic!("{id} is not drawn"));
        assert!(
            button.top() >= px(0.) && button.bottom() <= px(420.),
            "{id} is off the screen: {button:?}"
        );
    }
    tap(&view, cx, "close-ask-confirm");
    assert_eq!(closes(&view, cx, &wire).len(), 1, "the button answers");
}

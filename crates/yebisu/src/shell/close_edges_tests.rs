//! The edges of the close questions (F25, F26) and of a machine's + (F27):
//! who has the keys when something else is open, what changed meanwhile,
//! and what the last list cannot tell.
use super::{
    Runs,
    tests::{bounds, closes, document, draw, hold, list, tap},
};
use crate::{
    app::Smoke,
    palette::tests::support::connected,
    shell::{host_menus::MenuScope, space_close::CLOSE_TARGET_CHANGED},
};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

const BUILD: &str = "sidebar-core-space-pro-dev-default\0sp00000000000000000000000000000015";

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&Smoke) -> bool,
) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        draw(view, cx);
        if view.read_with(cx, |this, _| ready(this)) {
            return;
        }
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The Build space's second tab, with `change` made to it in the document.
fn change_build(host: &crate::core_mock::Host, change: impl Fn(&mut serde_json::Value)) {
    let mut doc: serde_json::Value =
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|error| panic!("fixture: {error}"));
    change(&mut doc["spaces"][0]["tabs"][1]);
    host.doc().set_silent(doc);
}

/// Find is open and a tab's × is tapped: after Cancel the keys are Find's
/// again, not the terminal's, which takes none while Find is open.
#[gpui::test]
fn f25_the_keys_go_back_to_find(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    let (client, _requests) =
        crate::find::peer::connect_quiet(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    wait(&view, cx, "a host with Find", |this| {
        crate::find_view::available(&this.terminal)
    });
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_find(window, cx)));
    draw(&view, cx);
    assert!(view.read_with(cx, |this, _| this.find.is_some()), "fixture");
    tap(&view, cx, "shell-tab-close-0");
    assert!(view.read_with(cx, |this, _| this.close_question_open()));
    cx.simulate_keystrokes("escape");
    draw(&view, cx);
    cx.update(|window, cx| {
        let this = view.read(cx);
        assert!(!this.close_question_open());
        let bar = this.find.as_ref().unwrap_or_else(|| panic!("Find closed"));
        assert!(bar.focus_handle().is_focused(window), "Find has the keys");
    });
}

/// Settings opened from the keyboard covers a question: the question goes,
/// and Settings has the keys.
#[gpui::test]
fn f25_settings_over_a_question_ends_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    closes(&view, cx, &wire);
    tap(&view, cx, "shell-tab-close-0");
    assert!(view.read_with(cx, |this, _| this.close_question_open()));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.open_settings_from_shortcut(window, cx));
    });
    draw(&view, cx);
    cx.update(|window, cx| {
        let this = view.read(cx);
        assert!(this.settings_modal);
        assert!(!this.close_question_open(), "nothing waits under Settings");
        assert!(this.settings_focus.is_focused(window), "Settings' keys");
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(closes(&view, cx, &wire), [""; 0]);
}

/// Herdr 2's Close pane question stays on screen when the window becomes
/// too small for a terminal: Return never answers one nobody sees.
#[gpui::test]
fn f25_a_pane_question_is_never_open_unseen(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    view.update(cx, |this, _| {
        this.run_action(Command::SplitRight)
            .unwrap_or_else(|e| panic!("split: {e}"));
    });
    wait(&view, cx, "two panes", |this| {
        this.core_tabs().iter().any(|tab| tab.panes.len() == 2)
    });
    view.update(cx, |this, cx| {
        this.run_action(Command::ClosePane)
            .unwrap_or_else(|e| panic!("close pane: {e}"));
        cx.notify();
    });
    draw(&view, cx);
    assert!(bounds(cx, "pane-close").is_some(), "asked");
    cx.simulate_resize(size(px(1200.), px(150.)));
    draw(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(this.shell.fit.too_small.is_some(), "fixture: too small");
        assert!(this.close_question_open());
    });
    assert!(bounds(cx, "pane-close").is_some(), "still on screen");
    view.update(cx, |this, cx| {
        this.terminal.link.generation = this.terminal.link.generation.wrapping_add(1);
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(!this.close_question_open(), "its connection is gone");
    });
}

/// Close Space names the terminals it asked about too: one that joined the
/// space while the question was open is not closed with it.
#[gpui::test]
fn f25_a_space_that_got_a_terminal_is_not_closed(cx: &mut TestAppContext) {
    let (view, cx, wire, host) = document(cx);
    list(&view, cx, &[("t1", "shell"), ("t2", "shell")]);
    closes(&view, cx, &wire);
    hold(&view, cx, BUILD);
    tap(&view, cx, "sidebar-long-press-space.close");
    assert!(view.read_with(cx, |this, _| this.close_question_open()));
    host.set_live(&["t1", "t2", "t30", "t31"]);
    change_build(&host, |tab| {
        let mut added = tab["root"]["children"][0].clone();
        added["id"] = "p00000000000000000000000000000031".into();
        added["content"]["terminal"] = "t31".into();
        if let Some(children) = tab["root"]["children"].as_array_mut() {
            children.push(added);
        }
    });
    wait(&view, cx, "the third terminal", |this| {
        this.doc_names().is_some_and(|doc| {
            let mut tabs = doc.spaces.iter().flat_map(|space| &space.tabs);
            tabs.any(|tab| tab.panes.contains(&"t31".to_owned()))
        })
    });
    let answer = view.update(cx, |this, _| this.confirm_space_close());
    let refused = answer.err().map(|error| error.to_string());
    assert!(
        refused.is_some_and(|why| why.contains(CLOSE_TARGET_CHANGED)),
        "refused"
    );
    assert_eq!(closes(&view, cx, &wire), [""; 0]);
}

/// A `space-<ms>` row whose tabs are not known yet asks: its server still
/// has a live terminal.
#[gpui::test]
fn f25_a_space_whose_tabs_are_unknown_asks(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    let (backend, _receipts) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        let target = crate::core::SessionTarget {
            host: this.terminal.reconnect.target.clone(),
            name: "space-17".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        };
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core = Some(
            crate::core::Session::start_named(
                target,
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
                Default::default(),
            )
            .unwrap_or_else(|e| panic!("start: {e}")),
        );
    });
    wait(&view, cx, "the named session", |this| {
        this.terminal.live.connected && !this.core_tabs().is_empty()
    });
    let id = view.read_with(cx, |this, _| this.core_tabs()[0].panes[0].clone());
    list(&view, cx, &[(&id, "shell")]);
    view.update(cx, |this, _| {
        let host = this.terminal.reconnect.target.clone();
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        let space = Some(core.name().to_owned());
        core.publish_sessions(this.terminal.live.input_epoch, Vec::new());
        assert!(this.core_tabs().is_empty(), "fixture");
        let shown = MenuScope { host, space };
        this.begin_space_close(&shown, "Space", point(px(40.), px(200.)))
            .unwrap_or_else(|e| panic!("close: {e}"));
        assert!(this.close_question_open(), "it asks");
    });
}

/// A terminal of another machine can be out of the list only because that
/// machine does not answer, and a holder that was lost is no end: both ask.
#[gpui::test]
fn f25_only_a_known_end_skips_the_question(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    let runs = |cx: &mut VisualTestContext, id: &str| {
        view.read_with(cx, |this, _| this.core_runs(&[id.to_owned()]))
    };
    list(&view, cx, &[("box/t7", "program"), ("t7", "program")]);
    list(&view, cx, &[]);
    assert_eq!(runs(cx, "box/t7"), Runs::Unknown, "box does not answer");
    assert_eq!(runs(cx, "t7"), Runs::Ended);
    list(&view, cx, &[("t8", "shell")]);
    list(&view, cx, &[("t8", "lost")]);
    assert_eq!(runs(cx, "t8"), Runs::Unknown, "its holder was lost");
    list(&view, cx, &[("box/t9", "ended")]);
    assert_eq!(runs(cx, "box/t9"), Runs::Ended, "a listed end counts");
}

/// A name from the host cannot turn the question's text around.
#[gpui::test]
fn f25_a_name_cannot_reorder_the_question(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    view.update(cx, |this, _| {
        let shown = this.close_shown();
        this.ask_close_terminal(shown, "w1:p1", "a\u{202e}b\u{2066}\nc", None)
            .unwrap_or_else(|e| panic!("ask: {e}"));
        let ask = this.shell.close.ask.as_ref();
        assert_eq!(ask.map(|ask| ask.title.as_str()), Some("Close ab c?"));
    });
}

/// A terminal in a tab the iPad may not change is refused from an agent
/// row too, when another space is on screen.
#[gpui::test]
fn f26_a_protected_tab_elsewhere_keeps_its_terminal(cx: &mut TestAppContext) {
    let (view, cx, wire, host) = document(cx);
    change_build(&host, |tab| tab["root"]["type"] = "stack".into());
    wait(&view, cx, "the protected tab", |this| {
        this.doc_names()
            .is_some_and(|doc| doc.spaces[0].tabs[1].protected)
    });
    view.update(cx, |this, _| {
        let id = "sp00000000000000000000000000000016".to_owned();
        this.try_core_command(crate::core::Command::SelectDocSpace(Some(id)))
            .unwrap_or_else(|e| panic!("select: {e}"));
    });
    wait(&view, cx, "the other space", |this| {
        (this.core_tabs().iter()).any(|tab| tab.panes == ["t30".to_owned()])
    });
    closes(&view, cx, &wire);
    view.update(cx, |this, _| {
        let shown = this.close_shown();
        let build = MenuScope {
            host: shown.host.clone(),
            space: Some("default\0sp00000000000000000000000000000015".into()),
        };
        let rows = this.space_terminals(&build);
        let ids = rows.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids, ["t1"], "the space's list leaves it out");
        this.ask_close_terminal(shown, "t2", "agent", None)
            .and_then(|()| this.confirm_close())
            .unwrap_or_else(|e| panic!("close: {e}"));
    });
    assert_eq!(closes(&view, cx, &wire), [""; 0]);
}

/// In a compact window the drawer closes under a space's question, which
/// then lies over the terminal: its touches are never the terminal's, nor
/// are those on the list of a space's terminals.
#[gpui::test]
fn f25_a_compact_space_question_takes_its_touches(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    cx.simulate_resize(size(px(320.), px(834.)));
    draw(&view, cx);
    for (item, card) in [
        ("sidebar-space-terminals", "close-picker"),
        ("sidebar-long-press-space.close", "sidebar-space-close"),
    ] {
        tap(&view, cx, "shell-compact-menu");
        hold(&view, cx, "sidebar-space-sandbox-w1");
        tap(&view, cx, item);
        let at = bounds(cx, card)
            .unwrap_or_else(|| panic!("{card} is not painted"))
            .center();
        cx.update(|window, cx| {
            let layers = view.read(cx).front_layers.clone();
            assert!(layers.covers(at, window), "{card}");
        });
        view.update(cx, |this, cx| {
            this.shell.close.picker = None;
            this.close_compact_panel();
            cx.notify();
        });
        draw(&view, cx);
    }
}

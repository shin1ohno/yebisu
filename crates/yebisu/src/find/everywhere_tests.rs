//! Issue 1633: Find in every open terminal.
use super::{Everywhere, HIDDEN, Outcome};
use crate::{
    app::Smoke,
    core_mock::Host,
    find::core_find::tests::{marked, printed, reads, settle, type_query, wait},
};
use gpui::{Modifiers, TestAppContext, VisualTestContext};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).map(|bounds| bounds.center());
    let at = at.unwrap_or_else(|| panic!("{id} is not painted"));
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn find(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(sheprd_commands::platform_default("cmd-f"));
}

fn list(this: &Smoke) -> Option<&Everywhere> {
    this.find.as_ref()?.everywhere.as_ref()
}

fn searched(this: &Smoke) -> bool {
    list(this).is_some_and(Everywhere::finished)
}

/// t1 is drawn; t2 printed 50 lines, and t3 never answers.
fn host() -> Host {
    let host = Host::default();
    host.history().enable(100_000);
    host.history().print("t2", 50);
    host.history().silence("t3");
    host.set_live(&["t1", "t2", "t3"]);
    host
}

#[gpui::test]
fn issue_1633_a_match_in_another_terminal_is_listed_and_opened(cx: &mut TestAppContext) {
    let host = host();
    let (view, wire, cx) = printed(cx, &host, 300);
    while wire.try_recv().is_ok() {}
    find(cx);
    assert!(
        cx.debug_bounds("search-everywhere").is_none(),
        "no query yet"
    );
    type_query(&view, cx, "t2:000001");
    settle(&view, cx);
    assert!(
        host.history().attaches("t2").is_empty(),
        "read without a tap"
    );
    click(cx, "search-everywhere");
    wait(&view, cx, "every terminal searched", searched);
    view.read_with(cx, |this, _| {
        let list = list(this).unwrap_or_else(|| panic!("no list"));
        let line = "t2:0000019".to_owned();
        assert_eq!(list.lines(), [("pro-dev".into(), "t2".into(), line, 10)]);
        assert_eq!(list.missed().len(), 1, "{:?}", list.missed());
    });
    cx.simulate_keystrokes("enter");
    wait(&view, cx, "the match in its terminal", |this| {
        reads(this, "10 / 10") && marked(this).as_deref() == Some("t2:0000019")
    });
    assert!(view.read_with(cx, |this, _| list(this).is_none()));
    let typed = wire.try_iter().map(|(_, bytes)| bytes).collect::<Vec<_>>();
    assert!(typed.is_empty(), "a terminal got {typed:?}");
}

/// Settings › Display, Terminal text: Hidden. The list says how many there
/// are, not what a terminal shows.
#[gpui::test]
fn a_match_in_hidden_text_is_only_counted(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let found = Outcome::Found {
        total: 3,
        line: "token=secret".into(),
    };
    view.update(cx, |this, _| {
        assert_eq!(this.shown_match(&found), (3, "token=secret".into()));
        this.terminal_look.text_hidden = true;
        assert_eq!(this.shown_match(&found), (3, HIDDEN.into()));
    });
}

#[gpui::test]
fn issue_1633_another_query_or_escape_closes_the_list(cx: &mut TestAppContext) {
    let host = host();
    let (view, _wire, cx) = printed(cx, &host, 300);
    find(cx);
    type_query(&view, cx, "00049");
    settle(&view, cx);
    click(cx, "search-everywhere");
    wait(&view, cx, "both rows", |this| {
        searched(this) && list(this).is_some_and(|list| list.lines().len() == 2)
    });
    assert!(cx.debug_bounds("find-everywhere-row-1").is_some());
    cx.simulate_keystrokes("down");
    let selected = |this: &Smoke| list(this).map(|list| list.selected);
    assert_eq!(view.read_with(cx, |this, _| selected(this)), Some(1));
    type_query(&view, cx, "00048");
    settle(&view, cx);
    assert!(cx.debug_bounds("find-everywhere").is_none(), "an old list");
    click(cx, "search-everywhere");
    wait(&view, cx, "a new list", searched);
    cx.simulate_keystrokes("escape");
    settle(&view, cx);
    assert!(view.read_with(cx, |this, _| this.find.is_none()));
    assert!(cx.debug_bounds("find-everywhere").is_none());
}

/// A row of a connection that is gone opens nothing.
#[gpui::test]
fn issue_1633_a_row_of_an_older_connection_is_refused(cx: &mut TestAppContext) {
    let host = host();
    let (view, _wire, cx) = printed(cx, &host, 300);
    find(cx);
    type_query(&view, cx, "t2:");
    settle(&view, cx);
    click(cx, "search-everywhere");
    wait(&view, cx, "the row", searched);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let list = this.find.as_mut().and_then(|bar| bar.everywhere.as_mut());
            let list = list.unwrap_or_else(|| panic!("no list"));
            list.found[0].source.generation += 1;
            this.open_found(Some(0), window, cx);
            assert!(this.find_jump.is_none());
            let status = &this.terminal.live.status;
            assert!(status.contains("Stale"), "{status}");
        });
    });
}

/// Every control of the bar stays reachable in a narrow window, and so does
/// the list.
#[gpui::test]
fn issue_1633_the_bar_and_its_list_fit_a_narrow_window(cx: &mut TestAppContext) {
    let host = host();
    let (view, _wire, cx) = printed(cx, &host, 300);
    cx.simulate_resize(gpui::size(gpui::px(320.), gpui::px(800.)));
    settle(&view, cx);
    find(cx);
    type_query(&view, cx, "00049");
    settle(&view, cx);
    click(cx, "search-everywhere");
    wait(&view, cx, "the rows", searched);
    for id in [
        "search-everywhere",
        "search-close",
        "find-everywhere",
        "find-everywhere-row-1",
    ] {
        let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        let (left, right) = (f32::from(bounds.left()), f32::from(bounds.right()));
        assert!(left >= 0. && right <= 320., "{id}: {left} to {right}");
    }
    let arrow = cx.debug_bounds("search-previous").map(|b| b.size);
    let room = gpui::size(gpui::px(44.), gpui::px(44.));
    assert_eq!(arrow, Some(room), "a finger's room");
    let field = cx
        .debug_bounds("terminal-search-field")
        .map(|b| f32::from(b.size.width));
    assert!(
        field.is_some_and(|width| width >= 60.),
        "the field is {field:?} wide"
    );
}

/// What the person does after choosing a row is not taken over by its search.
#[gpui::test]
fn issue_1633_typing_or_moving_on_ends_the_waiting_search(cx: &mut TestAppContext) {
    let host = host();
    let (view, _wire, cx) = printed(cx, &host, 300);
    let jump = |this: &mut Smoke| {
        this.find_jump = Some(super::Jump {
            host: "pro-dev".into(),
            address: "t2".into(),
            query: "t2".into(),
            until: std::time::Instant::now() + super::JUMP,
        });
    };
    view.update(cx, |this, _| jump(this));
    cx.simulate_input("x");
    settle(&view, cx);
    assert!(
        view.read_with(cx, |this, _| this.find_jump.is_none()),
        "typed"
    );
    view.update(cx, |this, _| {
        jump(this);
        this.core_command(crate::core::Command::FocusAddress("t1".into()));
        assert!(this.find_jump.is_none(), "moved on");
        // The same address on another host is another terminal.
        jump(this);
        if let Some(jump) = this.find_jump.as_mut() {
            jump.host = "other".into();
        }
    });
    view.update(cx, |_, cx| cx.notify());
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        assert!(this.find_jump.is_none(), "another host");
        assert!(this.find.is_none(), "searched on another host");
    });
}

/// A host that lost its connection is named, not left out.
#[gpui::test]
fn issue_1633_a_host_that_is_not_connected_is_named(cx: &mut TestAppContext) {
    let host = host();
    let (view, _wire, cx) = printed(cx, &host, 300);
    view.update(cx, |this, _| {
        let mut off = crate::terminal_view::TerminalView::default();
        off.reconnect.target = "away".into();
        off.core_mode = true;
        this.board.hidden_core.insert("away".into(), off);
    });
    find(cx);
    type_query(&view, cx, "nowhere");
    settle(&view, cx);
    click(cx, "search-everywhere");
    wait(&view, cx, "every terminal searched", searched);
    view.read_with(cx, |this, _| {
        let missed = list(this).map(|list| list.missed().join(", "));
        let missed = missed.unwrap_or_default();
        assert!(missed.contains("away (not connected)"), "{missed}");
    });
}

/// One connection reads one session of a host; the others are named.
#[gpui::test]
fn issue_1633_other_sessions_of_a_host_are_named(cx: &mut TestAppContext) {
    let host = host();
    let (view, _wire, cx) = printed(cx, &host, 300);
    find(cx);
    type_query(&view, cx, "nowhere");
    settle(&view, cx);
    for (others, notice) in [
        (0, None),
        (1, Some("1 other session on pro-dev")),
        (2, Some("2 other sessions on pro-dev")),
    ] {
        view.update(cx, |this, cx| {
            let epoch = this.terminal.live.input_epoch;
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("no core"));
            let mut rows = core.sessions(epoch);
            rows.retain(|row| row.name == core.name());
            assert_eq!(rows.len(), 1, "fixture: its own session");
            for number in 0..others {
                let mut row = rows[0].clone();
                row.name = format!("other-{number}");
                rows.push(row);
            }
            core.publish_sessions(epoch, rows);
            this.find_everywhere(cx);
            let missed = list(this).map(|list| list.missed().to_vec());
            let missed = missed.unwrap_or_default();
            let named = missed.iter().find(|line| line.contains("other"));
            assert_eq!(named.map(String::as_str), notice);
        });
    }
}

/// herdr-app#1987: a machine that is connected under two addresses is
/// searched over the one that leads; another session of it is searched too.
#[cfg(not(target_os = "ios"))]
#[gpui::test]
fn issue_1987_a_machine_under_two_addresses_is_searched_once(cx: &mut TestAppContext) {
    use crate::{
        core::{Session, SessionTarget},
        hosts::pin_support::{K1, accounts},
        terminal_view::TerminalView,
    };
    const LAN: &str = "me@192.0.2.10:22";
    const WAN: &str = "me@198.51.100.10:2222";
    for (session, hosts) in [("yebisu", &[LAN][..]), ("space-1", &[LAN, WAN])] {
        let host = host();
        let (view, _wire, cx) = printed(cx, &host, 300);
        let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
        view.update(cx, |this, _| {
            this.terminal.reconnect.target = LAN.into();
            this.setup.accounts =
                accounts(&[(LAN, K1), (WAN, K1)]).unwrap_or_else(|e| panic!("{e}"));
            let mut hidden = TerminalView::default();
            hidden.reconnect.target = WAN.into();
            hidden.core_mode = true;
            let generation = hidden.link.reset_for_core();
            // Dialed after both were trusted.
            this.terminal.link.trust = hidden.link.trust;
            let target = SessionTarget {
                host: WAN.into(),
                name: session.into(),
                focus: None,
                expected_core_id: None,
                initial_doc_selection: None,
            };
            let started = Session::start_named(
                target,
                generation,
                hidden.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
                Default::default(),
            );
            hidden.core = Some(started.unwrap_or_else(|e| panic!("{e}")));
            this.board.hidden_core.insert(WAN.into(), hidden);
            // Both list the two sessions, as the discovery of a device does;
            // the test's core has one id for each.
            let listed = b"\n\"begin\"\n[\"yebisu\",[\"c0ffee\",[]]]\n[\"space-1\",[\"c0ffee\",[]]]\n\"end\"\n";
            for view in this.board.terminals(&this.terminal) {
                if let Some(core) = &view.core {
                    let read = core.publish_discovery(None, "none.invalid", listed);
                    read.unwrap_or_else(|e| panic!("{e}"));
                }
            }
        });
        wait(&view, cx, "the other address", |this| {
            let hidden = &this.board.hidden_core[WAN];
            hidden.live.connected && !hidden.listed.rows.is_empty()
        });
        find(cx);
        type_query(&view, cx, "t2:000001");
        settle(&view, cx);
        click(cx, "search-everywhere");
        wait(&view, cx, "every terminal searched", searched);
        view.read_with(cx, |this, _| {
            let list = list(this).unwrap_or_else(|| panic!("no list"));
            let found = list.lines().into_iter().map(|(host, ..)| host);
            // Matches are listed as the hosts answer.
            let mut found = found.collect::<Vec<_>>();
            found.sort();
            assert_eq!(found, hosts, "{session}");
        });
    }
}

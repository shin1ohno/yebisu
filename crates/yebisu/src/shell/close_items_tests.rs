//! Close Terminal from an agent row's menu and from a space row's (F26),
//! through raw touches, with what the peer received.
use super::super::close_ask::tests::{bounds, closes, draw, hold, list, tap};
use crate::{
    app::Smoke,
    palette::tests::support::connected,
    shell::{
        HerdrKind,
        sidebar::{AgentIdentity, agent_menu::AgentMenu, view::SidebarTap},
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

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

fn tabs(this: &Smoke) -> Vec<Vec<String>> {
    this.core_tabs().into_iter().map(|tab| tab.panes).collect()
}

/// Herdr 1: the row's own pane closes, though another one has the focus,
/// and only after the answer.
#[gpui::test]
fn f26_an_agent_row_closes_its_terminal_on_herdr1(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    draw(&view, cx);
    closes(&view, cx, &wire);
    // The fixture's second space has an agent that is not in front.
    hold(&view, cx, "sidebar-agent-sandbox-w2:p2");
    tap(&view, cx, "sidebar-agent-close");
    let title = view.read_with(cx, |this, _| {
        this.shell.close.ask.as_ref().map(|ask| ask.title.clone())
    });
    assert!(
        title
            .as_deref()
            .is_some_and(|title| title.contains("second-agent")),
        "the question names the terminal: {title:?}"
    );
    assert_eq!(closes(&view, cx, &wire), [""; 0], "asked only");
    tap(&view, cx, "close-ask-confirm");
    assert_eq!(
        closes(&view, cx, &wire),
        [r#"pane.close {"pane_id":"w2:p2"}"#]
    );
}

/// Herdr 2: an agent in another tab ends; the tab in use stays as it is.
#[gpui::test]
fn f26_an_agent_row_closes_its_terminal_on_herdr2(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    let first = view.read_with(cx, |this, _| tabs(this)[0][0].clone());
    view.update(cx, |this, _| {
        this.run_action(Command::Tab)
            .unwrap_or_else(|e| panic!("new tab: {e}"));
    });
    wait(&view, cx, "a second tab", |this| tabs(this).len() == 2);
    let second = view.read_with(cx, |this, _| tabs(this)[1][0].clone());
    list(&view, cx, &[(&first, "agent"), (&second, "shell")]);
    draw(&view, cx);
    closes(&view, cx, &wire);
    hold(
        &view,
        cx,
        &format!("sidebar-core-agent-private-core-{first}"),
    );
    tap(&view, cx, "sidebar-agent-close");
    assert_eq!(closes(&view, cx, &wire), [""; 0], "asked only");
    tap(&view, cx, "close-ask-confirm");
    let sent = closes(&view, cx, &wire);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&format!("\"{first}\"")), "{sent:?}");
    wait(&view, cx, "only the other tab", |this| {
        tabs(this) == [vec![second.clone()]]
    });
    view.read_with(cx, |this, _| assert!(this.terminal.live.connected));
}

/// A row of another host, or drawn before a reconnect, lists Close
/// disabled with the reason.
#[gpui::test]
fn f26_a_row_elsewhere_says_why_it_cannot_close(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    view.read_with(cx, |this, _| {
        let now = this.close_shown();
        let menu = |host: &str, generation| AgentMenu {
            id: AgentIdentity {
                host: host.into(),
                kind: HerdrKind::Herdr1,
                pane: "w2:p2".into(),
            },
            tap: SidebarTap::Agent {
                host: host.into(),
                pane: "w2:p2".into(),
                boot: now.boot.clone(),
                generation,
            },
            at: Default::default(),
            epoch: String::new(),
        };
        let here = this.agent_close_target(&menu("sandbox", now.generation));
        assert_eq!(here.map(|(_, id)| id), Ok("w2:p2".to_owned()));
        assert_eq!(
            this.agent_close_target(&menu("other", now.generation)),
            Err(super::OTHER_HOST)
        );
        assert_eq!(
            this.agent_close_target(&menu("sandbox", now.generation.wrapping_sub(1))),
            Err(super::NOT_CONNECTED)
        );
    });
}

/// A space's menu lists its terminals when there are two or more, wide and
/// in the compact drawer; the one picked closes after the answer.
#[gpui::test]
fn f26_a_space_closes_one_of_its_terminals(cx: &mut TestAppContext) {
    for compact in [false, true] {
        let (view, cx, wire) = connected(cx, false);
        if compact {
            cx.simulate_resize(size(px(320.), px(834.)));
            draw(&view, cx);
            tap(&view, cx, "shell-compact-menu");
        }
        closes(&view, cx, &wire);
        hold(&view, cx, "sidebar-space-sandbox-w2");
        assert!(
            bounds(cx, "sidebar-space-terminals").is_none(),
            "one terminal alone is Close Space"
        );
        view.update(cx, |this, cx| {
            this.shell.sidebar.long_press = None;
            cx.notify();
        });
        hold(&view, cx, "sidebar-space-sandbox-w1");
        tap(&view, cx, "sidebar-space-terminals");
        assert!(
            bounds(cx, "close-picker-row-0").is_some(),
            "compact {compact}"
        );
        tap(&view, cx, "close-picker-row-1");
        assert_eq!(closes(&view, cx, &wire), [""; 0], "asked only");
        tap(&view, cx, "close-ask-confirm");
        assert_eq!(
            closes(&view, cx, &wire),
            [r#"pane.close {"pane_id":"w1:p3"}"#],
            "compact {compact}"
        );
    }
}

/// The … menu closes one of two panes on Herdr 1, as on Herdr 2.
#[gpui::test]
fn f26_the_more_menu_closes_a_herdr1_pane(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    closes(&view, cx, &wire);
    tap(&view, cx, "shell-more");
    tap(&view, cx, "shell-overflow-item-Close pane…");
    assert_eq!(closes(&view, cx, &wire), [""; 0], "asked only");
    tap(&view, cx, "close-ask-confirm");
    assert_eq!(
        closes(&view, cx, &wire),
        [r#"pane.close {"pane_id":"w1:p1"}"#]
    );
}

/// Herdr 2: a document space's menu closes one terminal of it, also when
/// another space is on screen.
#[gpui::test]
fn f26_a_document_space_closes_one_of_its_terminals(cx: &mut TestAppContext) {
    use super::super::close_ask::tests::document;
    for elsewhere in [false, true] {
        let (view, cx, wire, _host) = document(cx);
        let space = if elsewhere { "16" } else { "15" };
        view.update(cx, |this, _| {
            let id = format!("sp000000000000000000000000000000{space}");
            this.try_core_command(crate::core::Command::SelectDocSpace(Some(id)))
                .unwrap_or_else(|e| panic!("select: {e}"));
        });
        wait(&view, cx, "the space is drawn", |this| {
            tabs(this).concat().contains(&"t30".to_owned()) == elsewhere && !tabs(this).is_empty()
        });
        list(
            &view,
            cx,
            &[("t1", "shell"), ("t2", "agent"), ("t30", "shell")],
        );
        closes(&view, cx, &wire);
        hold(
            &view,
            cx,
            "sidebar-core-space-pro-dev-default\0sp00000000000000000000000000000015",
        );
        tap(&view, cx, "sidebar-space-terminals");
        let rows = view.read_with(cx, |this, _| {
            let picker = this.shell.close.picker.clone();
            picker.map_or_else(Vec::new, |picker| picker.rows)
        });
        assert_eq!(
            rows,
            [
                ("t1".to_owned(), "1 · shell".to_owned()),
                ("t2".to_owned(), "2 · agent t2".to_owned()),
            ]
        );
        tap(&view, cx, "close-picker-row-1");
        assert_eq!(closes(&view, cx, &wire), [""; 0], "asked only");
        tap(&view, cx, "close-ask-confirm");
        let sent = closes(&view, cx, &wire);
        assert_eq!(sent.len(), 1, "elsewhere {elsewhere}: {sent:?}");
        assert!(sent[0].contains("\"t2\""), "{sent:?}");
        view.read_with(cx, |this, _| {
            assert!(this.terminal.live.connected);
            assert!(!tabs(this).is_empty(), "the drawn space stays");
        });
    }
}

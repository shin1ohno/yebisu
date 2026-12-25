//! herdr-app#63: agents that already run in the Herdr 1 daemon and in
//! herdr-core of one saved host are listed together and opened in place.
use super::agent_menu::{click, focused, h1_received, middle, settle, wait_for};
use crate::{
    app::Smoke,
    shell::{HerdrKind, herdr2_frame::CoreStatus},
    terminal_view::TerminalView,
};
use gpui::{Modifiers, MouseButton, TestAppContext, px, size};
use serde_json::json;

const HOST: &str = "paired";
const H1: &str = "sidebar-agent-paired-w1:p1";
const H2: &str = r"sidebar-core-agent-paired-yebisu\u{0}t2";

#[gpui::test]
fn issue_63_both_herdrs_agents_are_listed_and_opened_where_they_run(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let core = crate::core_mock::Host::default();
    let (backend, _wire) = core
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let (client, daemon) =
        crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(HOST.into(), "yebisu".into(), None, cx)
            .unwrap_or_else(|e| panic!("connect: {e}"));
        let mut other = TerminalView::default();
        other.reconnect.begin(HOST.into());
        let generation = other.link.reset();
        other.link.install(generation, Ok(client));
        this.board.hidden.insert(HOST.into(), other);
    });
    wait_for(&view, cx, "both are connected", |this| {
        this.terminal.live.connected
            && this.board.hidden.get(HOST).is_some_and(|other| {
                other.live.connected && crate::board::snapshot(&other.live).is_some()
            })
    });
    view.update(cx, |this, _| {
        let status = serde_json::from_value(json!({
            "app": "claude", "state": "working", "title": "agent t2",
        }))
        .unwrap_or_else(|e| panic!("status: {e}"));
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("core"))
            .statuses_mailbox()
            .publish(vec![CoreStatus {
                address: "t2".into(),
                status: Some(status),
            }]);
    });
    settle(&view, cx);
    h1_received(&view, &daemon, cx);
    let runs = core.asked("terminal.run").len();
    middle(cx, H1);

    let at = middle(cx, H2);
    click(cx, at, MouseButton::Left, Modifiers::none());
    wait_for(&view, cx, "herdr-core's agent is shown", |this| {
        this.terminal.herdr_kind() == HerdrKind::Herdr2 && focused(this).as_deref() == Some("t2")
    });
    settle(&view, cx);

    let at = middle(cx, H1);
    click(cx, at, MouseButton::Left, Modifiers::none());
    wait_for(&view, cx, "the daemon's agent is shown", |this| {
        this.terminal.herdr_kind() == HerdrKind::Herdr1 && this.terminal.reconnect.target == HOST
    });
    let asked = h1_received(&view, &daemon, cx);
    assert!(
        asked
            .iter()
            .any(|request| request.contains("pane.focus") && request.contains("w1:p1")),
        "the daemon was not asked for its own pane: {asked:?}"
    );
    for started in ["create", "split", "start"] {
        assert!(
            !asked.iter().any(|request| request.contains(started)),
            "{asked:?}"
        );
    }
    assert_eq!(core.asked("terminal.run").len(), runs, "a second agent ran");
    view.update(cx, |this, _| {
        this.board.hidden_core.clear();
    });
}

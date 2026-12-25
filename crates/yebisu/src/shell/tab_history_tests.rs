use super::*;
use crate::shell::shared_doc_rig::{Shared, block, tab};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;
use sheprd_client::protocol::ClientMessage;

const HOST: &str = "tab-history";

fn visit(space: &str, tab: &str) -> Visit {
    Visit {
        place: Place {
            host: HOST.into(),
            kind: HerdrKind::Herdr2,
            scope: "default".into(),
            space: Some(space.into()),
            tab: tab.into(),
        },
        pane: None,
    }
}

fn tabs(history: &TabHistory) -> Vec<&str> {
    let visits = history.visits.iter();
    visits.map(|visit| visit.place.tab.as_str()).collect()
}

#[test]
fn issue_1653_the_history_is_bounded_and_a_new_visit_forgets_what_was_ahead() {
    let mut history = TabHistory::default();
    let names = (0..130).map(|n| format!("t{n}")).collect::<Vec<_>>();
    for name in &names {
        history.note(visit("s", name), &names);
        history.note(visit("s", name), &names);
    }
    assert_eq!(history.visits.len(), 100);
    assert_eq!(tabs(&history)[99], "t129");
    // Back twice, then somewhere else: 128 and 129 are not ahead any more.
    history.at = 97;
    history.note(visit("s", "t127"), &names);
    assert_eq!(history.next(false, |_| true), Some(98));
    history.note(visit("s", "t3"), &names);
    assert_eq!(history.next(false, |_| true), None);
    assert_eq!(tabs(&history)[96..], ["t126", "t127", "t3"]);
}

#[test]
fn issue_1653_a_tab_that_closed_leaves_the_history() {
    let mut history = TabHistory::default();
    let all = ["a", "b"].map(str::to_owned);
    for name in ["a", "b", "a"] {
        history.note(visit("s", name), &all);
    }
    history.note(visit("other", "c"), &["c".to_owned()]);
    history.note(visit("s", "a"), &all);
    // "b" closes: the two visits of "a" around it are one.
    history.note(visit("s", "a"), &all[..1]);
    assert_eq!(tabs(&history), ["a", "c", "a"]);
    assert_eq!(history.at, 2);
    assert_eq!(history.next(true, |_| true), Some(1));
}

/// What is drawn on the way to a tab is no visit.
#[test]
fn issue_1653_the_tab_a_host_was_left_on_is_no_visit() {
    let mut history = TabHistory::default();
    for name in ["a", "b", "c"] {
        history.note(visit(name, name), &[name.to_owned()]);
    }
    history.going = Some((0, Instant::now()));
    history.note(visit("c", "c"), &["c".to_owned()]);
    history.note(visit("x", "x"), &["x".to_owned()]);
    history.note(visit("a", "a"), &["a".to_owned()]);
    assert_eq!((tabs(&history), history.at), (vec!["a", "b", "c"], 0));
    assert!(history.going.is_none());
}

fn press(cx: &mut VisualTestContext, direction: NavigationDirection) {
    let at = cx.debug_bounds("terminal-input");
    let at = at.unwrap_or_else(|| panic!("terminal")).center();
    let button = MouseButton::Navigate(direction);
    cx.simulate_mouse_down(at, button, Modifiers::none());
    cx.simulate_mouse_up(at, button, Modifiers::none());
}

fn at(id: &'static str) -> impl Fn(&Smoke) -> bool {
    move |this| {
        let tabs = this.core_tabs();
        tabs.iter().any(|tab| tab.active && tab.id == id)
    }
}

#[gpui::test]
fn issue_1653_side_buttons_go_through_the_tabs_of_every_space(cx: &mut TestAppContext) {
    let row = |id, terminal| tab(id, "row", vec![block(terminal)]);
    let doc = json!({"spaces": [
        {"id": "sp1", "name": "One", "tabs": [row("a", "t1"), row("b", "t2"), row("d", "t4")]},
        {"id": "sp2", "name": "Two", "tabs": [row("c", "t3")]},
    ]});
    let (shared, cx) = Shared::open(cx, HOST, doc, &["t1", "t2", "t3", "t4"]);
    let send = |cx: &mut VisualTestContext, command: CoreCommand| {
        shared.view.update(cx, |this, _| {
            let sent = this.try_core_command(command);
            sent.unwrap_or_else(|e| panic!("send: {e}"));
        });
    };
    shared.until(cx, "tab a", at("a"));
    send(cx, CoreCommand::SelectTab("b".into()));
    shared.until(cx, "tab b", at("b"));
    send(cx, CoreCommand::CloseTab("b".into()));
    shared.until(cx, "tab b gone", |this| this.core_tabs().len() == 2);
    send(cx, CoreCommand::SelectTab("a".into()));
    shared.until(cx, "tab a again", at("a"));
    send(cx, CoreCommand::SelectDocSpace(Some("sp2".into())));
    shared.until(cx, "tab c", at("c"));
    press(cx, NavigationDirection::Back);
    shared.until(cx, "Back to tab a", at("a"));
    press(cx, NavigationDirection::Forward);
    shared.until(cx, "Forward to tab c", at("c"));
    shared.view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.visits, [true, false]);
        assert!(this.handoff.selection.is_none(), "no press on the terminal");
    });
    press(cx, NavigationDirection::Back);
    shared.until(cx, "Back again", at("a"));
    send(cx, CoreCommand::SelectTab("d".into()));
    shared.until(cx, "a new visit", at("d"));
    shared.view.update(cx, |this, cx| {
        assert_eq!(this.terminal.visits, [true, false], "c is not ahead now");
        assert!(this.run_command(Command::Forward, cx).is_err());
        // The same from the keys and the palette.
        this.run_command(Command::Back, cx)
            .unwrap_or_else(|e| panic!("Back: {e}"));
    });
    shared.until(cx, "Back from the palette", at("a"));
}

/// Herdr 1: a tab of another space, by one request and nothing else.
#[gpui::test]
fn issue_1653_side_buttons_go_back_on_herdr1(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) =
        crate::mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host(HOST);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some()
    }) {
        assert!(Instant::now() < deadline, "the peer");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    // The user is in another space's tab now, on the view and on the link.
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.snapshot.clone();
        let mut shown = shown.unwrap_or_else(|| panic!("snapshot"));
        let next = std::sync::Arc::make_mut(&mut shown);
        let mut space = next.workspaces[0].clone();
        let mut tab = next.tabs[0].clone();
        (space.workspace_id, tab.workspace_id) = ("w2".into(), "w2".into());
        tab.tab_id = "w2:t1".into();
        next.workspaces.push(space);
        next.tabs.push(tab);
        next.focused_workspace_id = Some("w2".into());
        next.focused_tab_id = Some("w2:t1".into());
        this.terminal.live.snapshot = Some(shown.clone());
        let inbox = this.terminal.link.inbox.lock();
        inbox.unwrap_or_else(|e| panic!("inbox: {e}")).snapshot = Some(shown);
        cx.notify();
    });
    cx.run_until_parked();
    while receipts.try_recv().is_ok() {}
    press(cx, NavigationDirection::Back);
    let mut requests = Vec::new();
    while requests.is_empty() {
        let message = receipts.recv_timeout(Duration::from_secs(20));
        match message.unwrap_or_else(|e| panic!("no request: {e}")) {
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let request: serde_json::Value =
                    serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                requests.push((
                    request["method"].clone(),
                    request["params"]["tab_id"].clone(),
                ));
            }
            ClientMessage::ClientShellPaneInput { .. } => panic!("the terminal got the press"),
            _ => {}
        }
    }
    assert_eq!(requests, [(json!("tab.focus"), json!("w1:t1"))]);
}

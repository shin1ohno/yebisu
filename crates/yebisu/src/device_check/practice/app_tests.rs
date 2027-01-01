//! The app itself with practice hosts behind their addresses: the dial hooks,
//! and what the record shows of a composition, a lost host and a wrong one.
use super::tests::{Rig, key as pressed, requests, text};
use super::*;
use crate::{
    app::Smoke,
    core::{Command, InitialDocSelection, SessionTarget},
    discard_recovery_tests::{has_destination, key, prepare, wait_frame},
    shell::HerdrKind,
    terminal::InputTarget,
};
use gpui::{Context, Entity, EntityInputHandler, TestAppContext, VisualTestContext, Window};
use yebisu_check::event::{Event, KeyPhase::Down};

type View = Entity<Smoke>;

fn on_window<R>(
    view: &View,
    cx: &mut VisualTestContext,
    act: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> R,
) -> R {
    cx.update(|window, cx| view.update(cx, |this, cx| act(this, window, cx)))
}

fn type_line(view: &View, cx: &mut VisualTestContext, line: &str) {
    on_window(view, cx, |this, window, cx| {
        prepare(this, window, cx);
        this.replace_text_in_range(None, line, window, cx);
        key(this, "enter", false, window, cx);
    });
}

fn target(this: &Smoke) -> Option<String> {
    match &this.terminal.input.destination.as_ref()?.target {
        InputTarget::Pane(id) | InputTarget::Popup(id) => Some(id.clone()),
    }
}

/// A window that shows practice host `h1`, connected by the app.
fn herdr1(cx: &mut TestAppContext) -> (View, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.select_host_kind(&address("h1"), HerdrKind::Herdr1);
        this.start_herdr1_connection(address("h1"), cx);
    });
    wait_frame(&view, cx, has_destination);
    (view, cx)
}

#[gpui::test]
fn the_app_types_into_herdr1_and_a_composition_ends_with_its_pane(cx: &mut TestAppContext) {
    let rig = Rig::start();
    let (view, cx) = herdr1(cx);
    type_line(&view, cx, "echo かな");
    let at = |pane: &str, what| (format!("h1/{pane}"), what);
    let first = [
        at("p1", text("echo かな")),
        at("p1", pressed("enter", Down)),
    ];
    assert_eq!(rig.received(2), first);
    on_window(&view, cx, |this, window, cx| {
        prepare(this, window, cx);
        this.replace_and_mark_text_in_range(None, "へんかん", None, window, cx);
    });
    rig.act(r#"{"do":"focus_pane","host":"h1","pane":"p2"}"#);
    wait_frame(&view, cx, |this| target(this).as_deref() == Some("p2"));
    // The late confirmation reaches neither pane; a fresh key reaches p2.
    on_window(&view, cx, |this, window, cx| {
        this.replace_text_in_range(None, "変換", window, cx);
        prepare(this, window, cx);
        key(this, "ctrl-a", false, window, cx);
    });
    let got = rig.received(3);
    assert_eq!(got[2..], [at("p2", pressed("ctrl-a", Down))]);
    rig.act(r#"{"do":"popup","host":"h1","show":true}"#);
    wait_frame(&view, cx, |this| target(this).as_deref() == Some("popup"));
    on_window(&view, cx, |this, window, cx| {
        prepare(this, window, cx);
        key(this, "ctrl-c", false, window, cx);
    });
    assert_eq!(rig.received(4)[3], at("popup", pressed("ctrl-c", Down)));
}

#[gpui::test]
fn a_lost_host_reconnects_once_restored_and_a_wrong_version_shows(cx: &mut TestAppContext) {
    let rig = Rig::start();
    let (view, cx) = herdr1(cx);
    let lost = |this: &Smoke| {
        let reader = this.terminal.link.reader.as_ref();
        !this.terminal.live.connected && reader.is_none_or(|reader| reader.is_finished())
    };
    rig.act(r#"{"do":"drop","host":"h1"}"#);
    wait_frame(&view, cx, lost);
    let dial = |cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.start_herdr1_connection(address("h1"), cx)
        });
    };
    dial(cx);
    wait_frame(&view, cx, |this| {
        this.terminal.live.status.contains("not reachable")
    });
    rig.act(r#"{"do":"restore","host":"h1"}"#);
    rig.wait_did("h1", "restore");
    dial(cx);
    wait_frame(&view, cx, has_destination);
    type_line(&view, cx, "back");
    assert_eq!(rig.received(2)[0].1, text("back"));
    rig.act(r#"{"do":"incompatible","host":"h1","on":true}"#);
    wait_frame(&view, cx, lost);
    dial(cx);
    wait_frame(&view, cx, |this| {
        this.terminal.live.version_mismatch.get().is_some()
    });
}

#[gpui::test]
fn the_app_draws_herdr2s_document_and_opens_a_tab_in_it(cx: &mut TestAppContext) {
    let rig = Rig::start();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let connected = view.update(cx, |this, cx| {
        // Test builds read the document only when a selection asks for it.
        let space = format!("sp{:032x}", 1);
        let target = SessionTarget {
            host: address("h2"),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(InitialDocSelection::Space(space)),
        };
        this.connect_core_target(target, cx)
    });
    connected.unwrap_or_else(|e| panic!("{e}"));
    let shows = |pane: &'static str| move |this: &Smoke| target(this).as_deref() == Some(pane);
    wait_frame(&view, cx, shows("p1"));
    let labels = view.update(cx, |this, _| {
        let tabs = this.core_tabs();
        tabs.iter().map(|tab| tab.label.clone()).collect::<Vec<_>>()
    });
    assert_eq!(labels, ["p1", "p2"]);
    type_line(&view, cx, "echo かな");
    rig.received(2);
    view.update(cx, |this, _| {
        let second = this.core_tabs()[1].id.clone();
        this.core_command(Command::SelectTab(second));
    });
    wait_frame(&view, cx, shows("p2"));
    type_line(&view, cx, "ls");
    // A command drops input the worker has not sent yet (`invalidate_input`).
    rig.received(4);
    view.update(cx, |this, _| this.core_command(Command::NewTab));
    wait_frame(&view, cx, shows("p3"));
    type_line(&view, cx, "new");
    let got = rig.received(6);
    let typed: Vec<_> = got.iter().step_by(2).cloned().collect();
    let at = |pane: &str, line: &str| (format!("h2/{pane}"), text(line));
    assert_eq!(
        typed,
        [at("p1", "echo かな"), at("p2", "ls"), at("p3", "new")]
    );
    let events = rig.events();
    let asked = requests(&events, "h2");
    for request in [
        ("terminal.detach", "p1"),
        ("terminal.attach", "p2"),
        ("terminal.run", ""),
        ("doc.set", "herdr-app"),
    ] {
        assert!(asked.contains(&request), "{request:?} in {asked:?}");
    }
}

/// What the host does not offer, the app greys out, and a gesture about it
/// could never pass here.
#[gpui::test]
fn herdr1_offers_every_command_the_app_has(cx: &mut TestAppContext) {
    use crate::actions::catalog;
    use sheprd_commands::Command as Run;
    let rig = Rig::start();
    let (view, cx) = herdr1(cx);
    let missing = view.update(cx, |this, _| {
        let rows = catalog(&this.terminal).into_iter().filter_map(|a| a.reason);
        rows.filter(|reason| reason.contains("does not advertise"))
            .count()
    });
    assert_eq!(missing, 0);
    let mut wanted = vec![("attach", "")];
    for (command, method, on, then) in [
        (Run::SplitRight, "pane.split", "p1", "p3"),
        (Run::SplitDown, "pane.split", "p3", "p4"),
        (Run::FocusLeft, "pane.focus_direction", "p4", "p1"),
        (Run::ResizeRight, "pane.resize", "p1", "p1"),
        (Run::NextPane, "pane.focus", "p3", "p3"),
        (Run::Zoom, "pane.zoom", "p3", "p3"),
        (Run::Zoom, "pane.zoom", "p3", "p3"),
        (Run::ClosePane, "pane.close", "p3", "p1"),
        (Run::Tab, "tab.create", "w1", "p5"),
        (Run::NextTab, "tab.focus", "t1", "p1"),
        (Run::TabNumber(2), "tab.focus", "t3", "p5"),
        (Run::CloseTab, "tab.close", "t3", "p1"),
        (Run::Workspace, "workspace.create", "", "p6"),
    ] {
        let ran = view.update(cx, |this, _| this.run_action(command));
        ran.unwrap_or_else(|e| panic!("{command:?}: {e}"));
        wanted.push((method, on));
        let asked = |events: &[Event]| {
            let mut all = requests(events, "h1");
            all.retain(|(method, _)| *method != "resize");
            all == wanted
        };
        rig.wait(method, asked);
        wait_frame(&view, cx, |this| {
            has_destination(this)
                && this.terminal.navigating.is_none()
                && target(this).as_deref() == Some(then)
        });
    }
}

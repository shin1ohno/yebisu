//! Herdr 2, in the app's window on a real connection: an act that the host
//! refuses or never answers ends alone (docs/terminal.md, "Herdr 2: one act
//! and the connection"), and what is typed right behind a tap follows one
//! rule for a tab, a pane, a space and a host.
use crate::{
    app::Smoke,
    core::{Command as Core, TabInfo},
    core_mock::doc::startup_probe,
    handoff_switch_tests::rig::Rig,
};
use gpui::{EntityInputHandler, TestAppContext};
use serde_json::json;
use sheprd_commands::Command;

const SPACE_A: &str = "sidebar-core-space-a-default\0sp00000000000000000000000000000015";
const SPACE_A2: &str = "sidebar-core-space-a-default\0sp00000000000000000000000000000016";
const SPACE_B: &str = "sidebar-core-space-b-default\0sp00000000000000000000000000000015";

#[derive(Clone, Copy, Debug)]
enum Act {
    Click(&'static str),
    Menu(&'static str),
    /// A command of the palette and the keyboard.
    Run(Command),
    /// A command whose control asks first, or draws only with an agent.
    Send(fn(&TabInfo) -> Core),
}
use Act::{Click, Menu, Run, Send};

fn act(rig: &mut Rig, act: Act) {
    match act {
        Click(selector) => rig.click(selector),
        Menu(item) => rig.menu(item),
        Run(command) => rig.view.update(rig.cx, |this, _| {
            this.run_action(command)
                .unwrap_or_else(|e| panic!("{command:?}: {e}"));
        }),
        Send(command) => rig.view.update(rig.cx, |this, _| {
            let tab = this.core_tabs().into_iter().find(|tab| tab.active);
            this.core_command(command(&tab.unwrap_or_else(|| panic!("no tab"))));
        }),
    }
}

/// What an act without effect leaves as it was: the connection, the tabs with
/// their panes, the host's terminals and its document.
#[derive(Debug, PartialEq)]
struct State {
    connected: bool,
    generation: u64,
    tabs: Vec<TabInfo>,
    live: Vec<String>,
    document: u64,
}

fn state(rig: &mut Rig) -> State {
    let peer = rig.connections[0].peer().clone();
    rig.view.update(rig.cx, |this, cx| {
        this.poll_terminal(cx);
        let ended = this.terminal.core.as_ref().is_none_or(|c| c.finished());
        State {
            connected: this.terminal.live.connected && !ended,
            generation: this.terminal.link.generation,
            tabs: this.core_tabs(),
            live: peer.live(),
            document: peer.doc().doc().1,
        }
    })
}

fn shown(rig: &mut Rig) -> String {
    rig.view
        .update(rig.cx, |this, _| this.shown_terminal())
        .unwrap_or_else(|| panic!("{}: no terminal", rig.row))
}

/// An act, the request the host refuses, and what the status line says first.
struct Case {
    act: Act,
    request: &'static str,
    said: &'static str,
    /// The host has a herdr-app document with two tabs and two spaces, or the
    /// iPad alone has tabs for it: two with one pane each.
    documented: bool,
}

const SPLIT: &str = "Could not split the Herdr 2 pane";
const TAB: &str = "Could not show the Herdr 2 tab";
const PANE: &str = "Could not show the Herdr 2 pane";

const CASES: &[Case] = &[
    case(Run(Command::SplitRight), "terminal.run", SPLIT, true),
    case(Run(Command::SplitRight), "terminal.attach", SPLIT, true),
    case(Run(Command::SplitDown), "terminal.run", SPLIT, false),
    case(Run(Command::SplitDown), "terminal.attach", SPLIT, false),
    case(Click("shell-tab-body-1"), "terminal.attach", TAB, true),
    case(Click("shell-tab-body-0"), "terminal.attach", TAB, false),
    case(
        Click(SPACE_A2),
        "terminal.attach",
        "Could not show the Herdr 2 space",
        true,
    ),
    case(
        Send(|_| Core::FocusAddress("t3".into())),
        "terminal.attach",
        PANE,
        true,
    ),
    case(
        Run(Command::Tab),
        "terminal.run",
        "Could not open a Herdr 2 tab",
        false,
    ),
    case(
        Run(Command::Tab),
        "terminal.attach",
        "Could not open a Herdr 2 tab",
        false,
    ),
    case(
        Run(Command::Tab),
        "terminal.run",
        "Could not open a Herdr 2 tab",
        true,
    ),
    case(
        Send(|tab| Core::ClosePane(tab.panes[1].clone())),
        "terminal.kill",
        "Could not close Herdr 2 pane",
        true,
    ),
    case(
        Send(|tab| Core::CloseTab(tab.id.clone())),
        "terminal.kill",
        "Could not close Herdr 2 tab",
        false,
    ),
];

const fn case(act: Act, request: &'static str, said: &'static str, documented: bool) -> Case {
    Case {
        act,
        request,
        said,
        documented,
    }
}

/// A Herdr 2 host in a window, with two tabs.
fn two_tabs(cx: &mut TestAppContext, documented: bool) -> Rig<'_> {
    let mut rig = Rig::arranged(cx, &[("a", true)], documented);
    if documented {
        rig.shows("a", "t1");
    } else {
        act(&mut rig, Run(Command::Tab));
        rig.shows("a", "t2");
    }
    rig
}

#[gpui::test]
fn an_act_that_the_host_refuses_ends_alone(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for case in CASES {
        let mut rig = two_tabs(cx, case.documented);
        rig.row = format!("{:?}, {} refused", case.act, case.request);
        let terminal = shown(&mut rig);
        let before = state(&mut rig);
        let peer = rig.connections[0].peer().clone();
        peer.runs().refuse(
            case.request,
            json!({"code": -32000, "message": "not today"}),
        );
        act(&mut rig, case.act);
        rig.commit("meanwhile");
        // Everything of the act is over once its reason or an end is here.
        rig.wait("the act goes on", |this| {
            this.terminal.reason().is_some() || !this.terminal.live.connected
        });
        let text = rig.view.read_with(rig.cx, |this, _| this.terminal_status());
        let host = format!("herdr-core refused {}: not today", case.request);
        let drawn = rig.said(&text);
        if !text.starts_with(case.said) || !text.ends_with(&host) || drawn.is_err() {
            wrong.push(format!("{}: said {text:?}, {drawn:?}", rig.row));
        }
        let after = state(&mut rig);
        if after != before {
            wrong.push(format!("{}:\n  {before:?}\n  {after:?}", rig.row));
        }
        if !after.connected {
            continue;
        }
        let arrived = format!("{terminal} text meanwhile");
        rig.arrives(0, &arrived);
        // The same act works once the host allows it.
        peer.runs().serve();
        act(&mut rig, case.act);
        let tabs = before.tabs;
        rig.wait("the act has no effect later", |this| {
            this.refresh_terminal_input();
            this.core_tabs() != tabs && this.terminal.input.ready
        });
        let now = rig.types(0, "fresh");
        if now != shown(&mut rig) {
            wrong.push(format!("{}: {now} got the next word", rig.row));
        }
        let mut got = rig.connections[0].received();
        got.retain(|line| !line.contains(" text fresh-"));
        if got != [arrived] {
            wrong.push(format!("{}: the host got {got:?}", rig.row));
        }
        rig.end();
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The client gives a request up after ten seconds.
#[gpui::test]
fn an_act_that_the_host_never_answers_ends_alone(cx: &mut TestAppContext) {
    let mut rig = two_tabs(cx, true);
    rig.row = "a split without an answer".into();
    let before = state(&mut rig);
    let peer = rig.connections[0].peer().clone();
    peer.runs().hold();
    act(&mut rig, Run(Command::SplitRight));
    rig.commit("meanwhile");
    rig.wait("the act goes on", |this| {
        this.terminal.reason().is_some() || !this.terminal.live.connected
    });
    let text =
        "Could not split the Herdr 2 pane: Herdr 2: herdr-core did not answer terminal.run in time";
    assert_eq!(rig.said(text), Ok(()));
    assert_eq!(state(&mut rig), before);
    rig.arrives(0, "t1 text meanwhile");
    peer.runs().release();
    rig.end();
}

/// The next tab is refused when the one on the screen was closed: its
/// program has ended, so its last screen stays, as after `exit`. The
/// connection goes on, and the tap on the other tab works later.
#[gpui::test]
fn a_closed_tab_stays_when_the_next_one_is_refused(cx: &mut TestAppContext) {
    let mut rig = two_tabs(cx, false);
    rig.row = "close, then no next tab".into();
    let before = state(&mut rig);
    let peer = rig.connections[0].peer().clone();
    peer.runs().refuse(
        "terminal.attach",
        json!({"code": -32000, "message": "not today"}),
    );
    act(&mut rig, Send(|tab| Core::CloseTab(tab.id.clone())));
    rig.wait("no reason came", |this| this.terminal.reason().is_some());
    let text =
        "Could not close Herdr 2 tab: Herdr 2: herdr-core refused terminal.attach: not today";
    assert_eq!(rig.said(text), Ok(()));
    let after = state(&mut rig);
    assert!(after.connected);
    assert_eq!(after.tabs, before.tabs);
    assert_eq!(after.live, ["t1"]);
    peer.runs().serve();
    act(&mut rig, Click("shell-tab-body-0"));
    rig.shows("a", "t1");
    assert_eq!(rig.types(0, "fresh"), "t1");
    rig.end();
}

/// Another client changed the document, and the host refuses the pane it
/// added: what is on the screen stays. The pane is drawn once the host allows
/// it, without another change, and so is the next change.
#[gpui::test]
fn a_changed_layout_that_is_refused_ends_nothing(cx: &mut TestAppContext) {
    let mut rig = two_tabs(cx, true);
    rig.row = "a changed document, then no pane".into();
    let tabs = state(&mut rig).tabs;
    let peer = rig.connections[0].peer().clone();
    let pane = |id: u32, terminal: &str| json!({"id": format!("p{id:032}"), "type": "block", "content": {"terminal": terminal}});
    let document = |panes: &[serde_json::Value]| {
        let id = format!("tb{:032}", 15);
        json!({"spaces": [{"id": format!("sp{:032}", 15), "name": "Build", "folder": "/src",
            "tabs": [{"id": id, "name": "one",
                "root": {"id": id, "type": "row", "children": panes}}]}]})
    };
    peer.runs().refuse(
        "terminal.attach",
        json!({"code": -32000, "message": "not today"}),
    );
    let three = [pane(15, "t1"), pane(16, "t2"), pane(17, "t3")];
    peer.doc().set_external(document(&three));
    rig.wait("no reason came", |this| {
        this.terminal.reason().is_some() || !this.terminal.live.connected
    });
    let text = "Could not show the changed Herdr 2 layout: Herdr 2: herdr-core refused \
        terminal.attach: not today";
    assert_eq!(rig.said(text), Ok(()));
    let after = state(&mut rig);
    assert!(after.connected);
    assert_eq!(after.tabs, tabs);
    rig.commit("meanwhile");
    rig.arrives(0, "t1 text meanwhile");
    peer.runs().serve();
    rig.wait("the refused change is never drawn", |this| {
        this.core_tabs()
            .iter()
            .any(|tab| tab.panes == ["t1", "t2", "t3"])
    });
    peer.doc().set_external(document(&three[..1]));
    rig.wait("the next change is not drawn", |this| {
        this.core_tabs().iter().any(|tab| tab.panes == ["t1"])
    });
    rig.end();
}

/// The document is slow, and no more changes of it can be queued: the terminal
/// that was started for one more tab or space ends again, as no tab holds it.
#[gpui::test]
fn a_tab_that_cannot_be_written_leaves_no_terminal(cx: &mut TestAppContext) {
    for new in [Run(Command::Tab), Send(|_| Core::NewDocSpace)] {
        let mut rig = two_tabs(cx, true);
        rig.row = format!("{new:?} with a full queue");
        let peer = rig.connections[0].peer().clone();
        peer.doc().hold_doc_get();
        assert!(peer.doc().wait_for_doc_get(), "{}: no read", rig.row);
        let said = |this: &mut Smoke| this.terminal.reason().is_some();
        while !rig.view.update(rig.cx, |this, _| said(this)) {
            let before = peer.live().len();
            assert!(before < 60, "{}: the queue never fills", rig.row);
            act(&mut rig, new);
            rig.wait("nothing comes of it", |this| {
                peer.live().len() > before || said(this)
            });
        }
        peer.doc().release_doc_get();
        rig.wait("a terminal is in no tab", |_| {
            let held = peer.doc().named_terminals();
            peer.live().iter().all(|terminal| held.contains(terminal))
        });
        rig.end();
    }
}

/// The document is read again between a split and its entry in the document:
/// the new pane stays and keeps the keys.
#[gpui::test]
fn a_split_stays_when_the_document_is_read_before_it_has_it(cx: &mut TestAppContext) {
    // Its own host, as the gate stops every reader of a host of this name.
    const HOST: &str = "split-before-the-write";
    const PHASE: &str = "doc-before-write";
    let mut rig = Rig::arranged(cx, &[(HOST, true)], true);
    rig.row = "a read before the write".into();
    let peer = rig.connections[0].peer().clone();
    peer.doc().hold_doc_get();
    assert!(peer.doc().wait_for_doc_get(), "no read");
    act(&mut rig, Run(Command::SplitRight));
    rig.shows(HOST, "t4");
    let split = state(&mut rig).tabs;
    let gate = startup_probe::install(HOST, PHASE, true);
    peer.doc().release_doc_get();
    assert!(gate.wait(), "the read does not end");
    // What is drawn first can be older than that read, and the worker's next
    // pass can have begun before it. The third one takes the read.
    let revision = |this: &Smoke| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map(|surface| surface.projection_revision)
    };
    for _ in 0..3 {
        let before = rig.view.update(rig.cx, |this, _| {
            let size = this.terminal.size.take();
            let size = size.unwrap_or_else(|| panic!("no size was sent"));
            this.terminal.resize_if_ready(size);
            revision(this)
        });
        rig.wait("nothing is drawn", |this| revision(this) > before);
    }
    assert_eq!(state(&mut rig).tabs, split);
    assert_eq!(rig.types(0, "word"), "t4");
    gate.release();
    startup_probe::remove(HOST, PHASE);
    rig.wait("the split is not written", |_| {
        peer.doc().sets().len() == 1 && peer.doc().named_terminals().len() == 5
    });
    assert_eq!(rig.types(0, "after"), "t4");
    rig.end();
}

/// Only the link's own end ends the connection, also in the middle of an act.
#[gpui::test]
fn a_link_lost_during_an_act_is_the_end(cx: &mut TestAppContext) {
    let mut rig = two_tabs(cx, true);
    rig.row = "the link ends during a split".into();
    let peer = rig.connections[0].peer().clone();
    peer.runs().hold();
    act(&mut rig, Run(Command::SplitRight));
    rig.wait("the host has no request", |_| peer.runs().waiting() == 1);
    rig.lose_the_link();
    let text = rig.view.read_with(rig.cx, |this, _| this.terminal_status());
    assert!(text.contains("lost"), "{text}");
    rig.end();
}

/// Types, pastes and composes as fast as a hand can after a tap: the app has
/// not heard from the host yet.
fn everything(rig: &mut Rig) {
    rig.copy_text("pasted");
    rig.view.update_in(rig.cx, |this, window, cx| {
        this.replace_text_in_range(None, "typed", window, cx);
        this.start_paste(false, cx);
        this.replace_and_mark_text_in_range(None, "かな", None, window, cx);
        this.replace_text_in_range(None, "仮名", window, cx);
    });
}

fn lines(terminal: &str, more: &[&str]) -> Vec<String> {
    let all = ["text typed", "paste pasted", "text 仮名"];
    let all = all.iter().chain(more);
    all.map(|what| format!("{terminal} {what}")).collect()
}

/// A tap on what is on the screen already moves nothing, so the next word is
/// for the pane that is seen.
#[gpui::test]
fn what_follows_a_tap_on_what_is_shown_arrives(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (name, tap, connection) in [
        ("the tab on the screen", Click("shell-tab-body-0"), 1),
        ("the space on the screen", Click(SPACE_A), 1),
        ("the pane in use", Menu("shell-overflow-item-Pane 1"), 1),
        (
            "the agent on the screen",
            Send(|tab| Core::FocusAddress(tab.panes[0].clone())),
            1,
        ),
        ("the space another host shows", Click(SPACE_B), 0),
    ] {
        let mut rig = Rig::new(cx, true, &["b", "a"]);
        rig.row = name.into();
        rig.shows("a", "t1");
        let host = rig.connections[connection].host;
        rig.while_the_worker_waits(host, |rig| {
            act(rig, tap);
            everything(rig);
        });
        rig.until_ready("not ready");
        rig.commit("end");
        let end = "t1 text end";
        rig.arrives(connection, end);
        let got = rig.connections[connection].received();
        if got != lines("t1", &["text end"]) {
            wrong.push(format!("{name}: {got:?}"));
        }
        let other = rig.connections[1 - connection].received();
        if !other.is_empty() {
            wrong.push(format!("{name}: the other host got {other:?}"));
        }
        rig.end();
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A tap that shows another pane: nothing made before that pane is on the
/// screen reaches it or the one before, and a paste says so.
#[gpui::test]
fn what_follows_a_tap_on_another_pane_waits_for_it(cx: &mut TestAppContext) {
    for (name, tap, terminal) in [
        ("another tab", Click("shell-tab-body-1"), "t3"),
        ("another space", Click(SPACE_A2), "t30"),
        ("another pane", Menu("shell-overflow-item-Pane 2"), "t2"),
        (
            "another agent",
            Send(|_| Core::FocusAddress("t30".into())),
            "t30",
        ),
    ] {
        let mut rig = Rig::new(cx, true, &["a"]);
        rig.row = name.into();
        rig.shows("a", "t1");
        rig.while_the_worker_waits("a", |rig| {
            act(rig, tap);
            everything(rig);
        });
        rig.shows("a", terminal);
        rig.wait("the paste says nothing", |this| {
            this.terminal.reason().is_some()
        });
        assert_eq!(
            rig.said("Paste cancelled: target changed"),
            Ok(()),
            "{name}"
        );
        assert_eq!(rig.types(0, "end"), terminal, "{name}");
        let mut got = rig.connections[0].received();
        got.retain(|line| !line.contains(" text end-"));
        assert_eq!(got, [""; 0], "{name}");
        rig.end();
    }
}

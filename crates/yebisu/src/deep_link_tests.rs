//! `yebisu://` links (parity #1826) on a view whose private Herdr 2 core runs
//! `t1` and `t2`: what one may move, and all it may not do.
use super::{DeepLink, Inbox, WAIT, herdr_mark, parse, written};
use crate::{
    app::Smoke,
    core::Command,
    palette::tests::support::connected,
    shell::{HerdrKind, sidebar::AgentIdentity},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::{Duration, Instant};

pub(super) const HOST: &str = "private-core";

/// The mark of the mock core (`core_mock.rs`), as a link to an address has it.
pub(super) fn mark() -> String {
    herdr_mark("c0ffee")
}

pub(super) fn focused(this: &Smoke) -> Option<String> {
    let snapshot = this.terminal.live.snapshot.as_ref()?;
    snapshot.focused_pane_id.clone()
}

pub(super) fn wait_focused(view: &Entity<Smoke>, cx: &mut VisualTestContext, address: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let now = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            focused(this)
        });
        if now.as_deref() == Some(address) {
            return;
        }
        assert!(Instant::now() < deadline, "{address}: still {now:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What the core's last list says it runs, `(address, name)`.
pub(super) fn list(this: &Smoke, terminals: &[(&str, Option<&str>)]) {
    let listed: Vec<_> = terminals
        .iter()
        .map(|(address, name)| {
            serde_json::from_value(serde_json::json!({
                "address": address, "name": name, "state": "live",
                // What a program calls itself is no name to be found by.
                "title": "titled",
            }))
            .unwrap_or_else(|error| panic!("{error}"))
        })
        .collect();
    let Some(core) = this.terminal.core.as_ref() else {
        panic!("no core");
    };
    core.statuses_mailbox().publish_list(&listed);
}

/// The view with `t1` in front, `t2` named "review", and two saved hosts, of
/// which only the first is connected.
pub(super) fn ready(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    crate::palette::tests::support::Wire,
) {
    let (view, cx, wire) = connected(cx, true);
    view.update(cx, |this, _| {
        this.setup.hosts = vec![HOST.into(), "me@other.example".into()];
        this.setup.loaded = true;
        list(this, &[("t1", None), ("t2", Some("review"))]);
    });
    // Both have a tab, as a person opened them.
    for address in ["t2", "t1"] {
        view.update(cx, |this, _| {
            this.try_core_command(Command::FocusAddress(address.into()))
                .unwrap_or_else(|error| panic!("{error}"));
        });
        wait_focused(&view, cx, address);
    }
    (view, cx, wire)
}

/// Hands `url` over as the system does and polls once.
pub(super) fn deliver(view: &Entity<Smoke>, cx: &mut VisualTestContext, url: &str) -> String {
    let url = url.to_owned();
    view.update(cx, |this, cx| {
        this.notifications.set_status("");
        let inbox = Inbox::default();
        this.deep_links.receive(Some(inbox.clone()));
        inbox.put(vec!["yebisu://open?machine=x&terminal=y".into(), url]);
        this.poll_deep_link(cx);
        this.notifications.visible_status().to_owned()
    })
}

/// Every host the view holds a connection or a dial for.
fn dialled(this: &Smoke) -> Vec<String> {
    let mut hosts: Vec<_> = this
        .board
        .hidden
        .keys()
        .chain(this.board.hidden_core.keys())
        .cloned()
        .collect();
    hosts.push(this.terminal.reconnect.target.clone());
    hosts.retain(|host| !host.is_empty());
    hosts
}

#[gpui::test]
fn issue_1826_a_link_shows_the_terminal_it_names(cx: &mut TestAppContext) {
    let (view, cx, wire) = ready(cx);
    let said = deliver(
        &view,
        cx,
        "yebisu://open?machine=private-core&terminal=review",
    );
    assert_eq!(said, "");
    wait_focused(&view, cx, "t2");
    let url = format!(
        "yebisu://open?machine=private-core&terminal=t1&herdr={}",
        mark()
    );
    assert_eq!(deliver(&view, cx, &url), "");
    wait_focused(&view, cx, "t1");
    let mut typed = String::new();
    wire.drain_text(&mut typed);
    assert_eq!(typed, "", "a link typed");
}

#[gpui::test]
fn issue_1826_a_link_that_leads_nowhere_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = ready(cx);
    let before = view.read_with(cx, |this, _| dialled(this));
    let link = |rest: &str| format!("yebisu://open?{rest}");
    for (url, want) in [
        (
            link("machine=nohost&terminal=t2"),
            "Link not opened: no saved host is named nohost",
        ),
        (
            link("machine=private-core&terminal=t99"),
            "Link not opened: no terminal t99 on private-core",
        ),
        // Saved, but not connected: a link never connects it.
        (
            link("machine=other&terminal=t2"),
            "Link not opened: other is not connected; open the link again when it is",
        ),
        // Another session of a connected host would need a connection too.
        (
            link("machine=private-core&session=space-7&terminal=t2"),
            "Link not opened: no terminal t2 on private-core",
        ),
        (
            link("machine=private-core&terminal=titled"),
            "Link not opened: no terminal titled on private-core",
        ),
        (
            link("machine=private-core%0A&terminal=t2"),
            "Link not opened: it is not a link yebisu made",
        ),
        (
            "yebisu://run?machine=private-core&terminal=t2".into(),
            "Link not opened: it is not a link yebisu made",
        ),
    ] {
        assert_eq!(deliver(&view, cx, &url), want, "{url}");
    }
    // Two terminals of one name: none is guessed.
    view.update(cx, |this, _| {
        list(this, &[("t1", Some("review")), ("t2", Some("review"))]);
    });
    assert_eq!(
        deliver(&view, cx, &link("machine=private-core&terminal=review")),
        "Link not opened: more than one terminal is named review on private-core"
    );
    // A panel is open: it keeps what the person is doing there.
    view.update(cx, |this, _| this.settings_modal = true);
    assert_eq!(
        deliver(&view, cx, &link("machine=private-core&terminal=t2")),
        "Link not opened: close the open panel first"
    );
    view.update(cx, |this, _| this.settings_modal = false);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.toggle_palette(window, cx)
                .unwrap_or_else(|error| panic!("{error}"));
        });
    });
    assert_eq!(
        deliver(&view, cx, &link("machine=private-core&terminal=t2")),
        "Link not opened: close the open panel first",
        "the palette"
    );
    // The worker did nothing for any of them.
    for _ in 0..20 {
        view.update(cx, |this, cx| {
            this.poll_deep_link(cx);
            this.poll_terminal(cx);
        });
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    view.read_with(cx, |this, _| {
        assert_eq!(focused(this).as_deref(), Some("t1"), "the view moved");
        assert_eq!(dialled(this), before, "a link dialled");
    });
    let mut typed = String::new();
    wire.drain_text(&mut typed);
    assert_eq!(typed, "");
}

/// A link that started the app waits for its host to connect on its own, and
/// gives up; it never takes a connected view away later.
#[gpui::test]
fn issue_1826_a_link_waits_only_while_nothing_can_be_typed_in(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    let start = Instant::now();
    let url = "yebisu://open?machine=private-core&terminal=review";
    let poll = |view: &Entity<Smoke>, cx: &mut VisualTestContext, after: Duration| {
        view.update(cx, |this, cx| {
            this.poll_deep_link_at(start + after, cx);
            (
                this.deep_links.waiting.is_some(),
                this.notifications.visible_status().to_owned(),
            )
        })
    };
    let connect = |view: &Entity<Smoke>, cx: &mut VisualTestContext, on: bool| {
        view.update(cx, |this, _| {
            this.terminal.live.connected = on;
            this.notifications.set_status("");
        });
    };
    let hand_over = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.deep_links.arrived.put(vec![url.into()]));
    };
    // Before the saved hosts are read the link is not looked at.
    view.update(cx, |this, _| this.setup.loaded = false);
    connect(&view, cx, false);
    hand_over(&view, cx);
    assert_eq!(poll(&view, cx, Duration::ZERO), (false, String::new()));
    view.update(cx, |this, _| this.setup.loaded = true);
    assert_eq!(poll(&view, cx, Duration::ZERO), (true, String::new()));
    let missed =
        "Link not opened: private-core is not connected; open the link again when it is".to_owned();
    assert_eq!(poll(&view, cx, WAIT), (false, missed), "waited on");
    // Connected in time: it goes there.
    connect(&view, cx, false);
    hand_over(&view, cx);
    assert!(poll(&view, cx, Duration::ZERO).0);
    connect(&view, cx, true);
    assert_eq!(poll(&view, cx, WAIT / 2), (false, String::new()));
    wait_focused(&view, cx, "t2");
}

/// The host is connected but has not listed its terminals: the link waits for
/// the list, and says what is wrong when none comes.
#[gpui::test]
fn issue_1826_a_link_waits_for_the_list_of_terminals(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    let url = "yebisu://open?machine=private-core&terminal=review";
    let start = Instant::now();
    view.update(cx, |this, cx| {
        if let Some(core) = this.terminal.core.as_ref() {
            core.statuses_mailbox().clear();
        }
        this.deep_links.arrived.put(vec![url.into()]);
        this.poll_deep_link_at(start, cx);
        assert!(this.deep_links.waiting.is_some(), "given up at once");
        list(this, &[("t1", None), ("t2", Some("review"))]);
        this.poll_deep_link_at(start, cx);
    });
    wait_focused(&view, cx, "t2");
}

/// The tabs come after the terminals: until then none is said to have no tab.
#[gpui::test]
fn issue_1826_a_link_waits_for_the_list_of_tabs(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    let url = "yebisu://open?machine=private-core&terminal=review";
    let start = Instant::now();
    view.update(cx, |this, cx| {
        let epoch = this.terminal.live.input_epoch;
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no core"));
        let rows = core.sessions(epoch);
        assert!(!rows.is_empty());
        core.publish_sessions(epoch, Vec::new());
        this.deep_links.arrived.put(vec![url.into()]);
        this.poll_deep_link_at(start, cx);
        assert!(this.deep_links.waiting.is_some(), "given up at once");
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("no core"))
            .publish_sessions(epoch, rows);
        this.poll_deep_link_at(start, cx);
    });
    wait_focused(&view, cx, "t2");
}

/// A terminal in no tab would get one: a link changes no layout.
#[gpui::test]
fn issue_1826_a_link_makes_no_tab(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    view.update(cx, |this, _| {
        list(this, &[("t1", None), ("t77", Some("loose"))]);
    });
    for terminal in ["loose".to_owned(), format!("t77&herdr={}", mark())] {
        let url = format!("yebisu://open?machine=private-core&terminal={terminal}");
        let said = deliver(&view, cx, &url);
        assert!(said.contains("is in no tab"), "{said}");
    }
}

/// Copy Link gives a link that leads back: names where they are clear, and
/// nothing for a host that is not saved.
#[gpui::test]
fn issue_1826_copy_link_leads_back_to_its_row(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    let row = |pane: &str| AgentIdentity {
        host: HOST.into(),
        kind: HerdrKind::Herdr2,
        pane: pane.into(),
    };
    view.update(cx, |this, cx| {
        this.copy_deep_link(&row("t2"), cx);
    });
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert_eq!(copied, "yebisu://open?machine=private-core&terminal=review");
    deliver(&view, cx, &copied);
    wait_focused(&view, cx, "t2");
    view.update(cx, |this, _| {
        let link = |this: &Smoke, pane| this.deep_link_to(&row(pane));
        let address = |terminal: &str| {
            let mark = mark();
            Ok(format!(
                "yebisu://open?machine=private-core&terminal={terminal}&herdr={mark}"
            ))
        };
        assert_eq!(link(this, "t1"), address("t1"));
        // A name two terminals share is no way back.
        list(this, &[("t1", Some("review")), ("t2", Some("review"))]);
        assert_eq!(link(this, "t2"), address("t2"));
        this.setup.hosts.clear();
        assert_eq!(link(this, "t2"), Err("No link: save this host first"));
    });
}

#[test]
fn issue_1826_a_link_is_read_as_untrusted_text() {
    let link = DeepLink {
        machine: "studio 日本 & more".into(),
        session: None,
        terminal: "box/t7=%".into(),
        herdr: None,
    };
    assert_eq!(parse(&written(&link)), Some(link.clone()));
    let session = DeepLink {
        session: Some("space-7".into()),
        herdr: Some(mark()),
        ..link
    };
    assert_eq!(parse(&written(&session)), Some(session));
    let long = format!("yebisu://open?machine=a&terminal={}", "x".repeat(257));
    let longer = format!(
        "yebisu://open?machine=a&terminal=b&note={}",
        "x".repeat(2048)
    );
    for refused in [
        "",
        "yebisu:",
        "yebisu://open",
        "yebisu://open?",
        "yebisu://open?machine=a",
        "yebisu://open?machine=&terminal=b",
        "yebisu://open?machine=a&terminal=%20",
        "yebisu://open?machine=a&machine=b&terminal=c",
        "yebisu://open?machine=a&terminal=b%00",
        "yebisu://open?machine=a&terminal=b%0d",
        "yebisu://open?machine=a&terminal=%E2%80%AEb",
        "yebisu://open?machine=a&terminal=%ff",
        "yebisu://open?machine=a&terminal=t1&herdr=",
        "yebisu://open?machine=a&terminal=t1&herdr=1234567",
        "yebisu://open?machine=a&terminal=t1&herdr=1234567G",
        "yebisu://open?machine=a&terminal=t1&herdr=12345678&herdr=12345678",
        "yebisu://opens?machine=a&terminal=b",
        "herdr://open?machine=a&terminal=b",
        "https://yebisu/open?machine=a&terminal=b",
        "日本語日本語日本語",
        &long,
        &longer,
    ] {
        assert_eq!(parse(refused), None, "{refused:?}");
    }
    // What else a link says is not read.
    assert_eq!(
        parse("YEBISU://open?machine=a&terminal=b&type=rm%20-rf&connect=1"),
        Some(DeepLink {
            machine: "a".into(),
            session: None,
            terminal: "b".into(),
            herdr: None,
        })
    );
}

/// The view is connected while the link waits for a list: what the person
/// does there meanwhile is not taken away by a link of before.
#[gpui::test]
fn issue_1826_typing_or_another_host_ends_a_waiting_link(cx: &mut TestAppContext) {
    let (view, cx, wire) = ready(cx);
    let url = "yebisu://open?machine=private-core&terminal=review";
    let wait = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            if let Some(core) = this.terminal.core.as_ref() {
                core.statuses_mailbox().clear();
            }
            this.deep_links.arrived.put(vec![url.into()]);
            this.poll_deep_link(cx);
            assert!(this.deep_links.waiting.is_some(), "fixture");
        });
    };
    let listed = |view: &Entity<Smoke>, cx: &mut VisualTestContext, why: &str| {
        view.update(cx, |this, cx| {
            list(this, &[("t1", None), ("t2", Some("review"))]);
            this.poll_deep_link(cx);
            assert!(this.deep_links.waiting.is_none(), "{why}: waits on");
        });
        for _ in 0..20 {
            view.update(cx, |this, cx| this.poll_terminal(cx));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        view.read_with(cx, |this, _| {
            assert_eq!(focused(this).as_deref(), Some("t1"), "{why}: moved");
        });
    };
    wait(&view, cx);
    cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
    cx.simulate_input("x");
    cx.run_until_parked();
    listed(&view, cx, "typed");
    let mut typed = String::new();
    wire.drain_text(&mut typed);
    assert_eq!(typed, "x", "fixture");
    // The link came over another host, and the person went to this one.
    wait(&view, cx);
    view.update(cx, |this, cx| {
        let over = this.deep_links.over.replace("me@other.example".into());
        assert_eq!(over.as_deref(), Some(HOST), "fixture");
        this.poll_deep_link(cx);
    });
    listed(&view, cx, "elsewhere");
}

#[path = "deep_link_address_tests.rs"]
mod address;

//! A link to a terminal without a name (parity #1826): `t1` of another Herdr
//! is another terminal, so the link says which Herdr it means.
use super::super::Found;
use super::{HOST, deliver, focused, herdr_mark, list, mark, parse, ready, wait_focused};
use crate::{
    app::Smoke,
    board::snapshot,
    core::Command,
    core_mock::{Host, paste::Probe},
    palette::tests::support::connected,
    shell::{HerdrKind, sidebar::AgentIdentity},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const ANEW: &str =
    "Link not opened: t1 may be another terminal now, as Herdr started anew; copy its link again";

fn row(kind: HerdrKind, host: &str, pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: host.into(),
        kind,
        pane: pane.into(),
    }
}

/// Copy Link for the terminal `pane`: the status line and the clipboard.
fn copy(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    id: &AgentIdentity,
) -> (String, Option<String>) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
    let said = view.update(cx, |this, cx| {
        this.copy_deep_link(id, cx);
        this.notifications.visible_status().to_owned()
    });
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    (said, text.filter(|text| !text.is_empty()))
}

fn link(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &AgentIdentity) -> String {
    let (said, url) = copy(view, cx, id);
    url.unwrap_or_else(|| panic!("{said}"))
}

/// Whether `url` finds its terminal, once the lists of the host are in.
fn leads(view: &Entity<Smoke>, cx: &mut VisualTestContext, url: &str) -> Result<(), String> {
    let link = parse(url).unwrap_or_else(|| panic!("{url}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let found = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.find_deep_link(&link)
        });
        match found {
            Found::Terminal(..) => return Ok(()),
            Found::Refused(reason) => return Err(reason),
            Found::Loading | Found::NotYet => {}
        }
        assert!(Instant::now() < deadline, "the lists never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Dials the host again; its core then calls itself `core_id`.
fn reconnect(view: &Entity<Smoke>, cx: &mut VisualTestContext, core_id: &str) {
    let (backend, _wire) = Host::with_core_id(core_id)
        .with_paste(false, Probe::default())
        .unwrap_or_else(|error| panic!("mock: {error}"));
    let boot = |this: &Smoke| Some(snapshot(&this.terminal.live)?.boot_id.clone());
    let before = view.read_with(cx, |this, _| boot(this));
    assert!(before.is_some());
    view.update(cx, |this, cx| {
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        let core = this.terminal.core.as_ref();
        this.terminal.live.connected
            && boot(this).is_some_and(|now| Some(now) != before)
            && core.and_then(|core| core.core_id()).as_deref() == Some(core_id)
    }) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "not connected again");
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, _| {
        list(this, &[("t1", None), ("t2", Some("review"))]);
    });
    // Both have a tab, as in `ready`.
    for address in ["t2", "t1"] {
        view.update(cx, |this, _| {
            this.try_core_command(Command::FocusAddress(address.into()))
                .unwrap_or_else(|error| panic!("{error}"));
        });
        wait_focused(view, cx, address);
    }
}

/// The connection's own boot is new after each reconnect, and says nothing
/// about the terminals: the link holds. It does not when the core lost its
/// state, though a `t1` is there again.
#[gpui::test]
fn issue_1826_an_address_leads_only_into_the_herdr_it_was_copied_from(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    let url = link(&view, cx, &row(HerdrKind::Herdr2, HOST, "t1"));
    assert_eq!(
        url,
        format!(
            "yebisu://open?machine=private-core&terminal=t1&herdr={}",
            mark()
        )
    );
    reconnect(&view, cx, "c0ffee");
    assert_eq!(leads(&view, cx, &url), Ok(()), "a reconnect");
    reconnect(&view, cx, "wiped");
    assert_eq!(deliver(&view, cx, &url), ANEW);
    // A name is a person's own, in whichever core.
    let named = "yebisu://open?machine=private-core&terminal=review";
    assert_eq!(leads(&view, cx, named), Ok(()), "a name");
}

/// Without the mark an address is no way to a terminal, not even to one that
/// is named like it; and with the mark a name is none.
#[gpui::test]
fn issue_1826_an_address_and_a_name_are_not_taken_for_each_other(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    let open = |rest: &str| format!("yebisu://open?machine=private-core&terminal={rest}");
    let bare = "Link not opened: t2 is an address without its Herdr; copy its link again";
    assert_eq!(deliver(&view, cx, &open("t2")), bare);
    view.update(cx, |this, _| {
        list(this, &[("t1", Some("t2")), ("t2", None)]);
    });
    assert_eq!(deliver(&view, cx, &open("t2")), bare);
    view.update(cx, |this, _| {
        list(this, &[("t1", None), ("t2", Some("t9"))]);
    });
    assert_eq!(
        deliver(&view, cx, &open(&format!("t9&herdr={}", mark()))),
        "Link not opened: no terminal t9 on private-core"
    );
    view.read_with(cx, |this, _| {
        assert_eq!(focused(this).as_deref(), Some("t1"))
    });
    // The address itself, with its mark.
    let url = open(&format!("t2&herdr={}", mark()));
    assert_eq!(deliver(&view, cx, &url), "");
    wait_focused(&view, cx, "t2");
}

/// A link that could not be checked later is not made.
#[gpui::test]
fn issue_1826_no_link_to_an_address_of_an_unknown_core(cx: &mut TestAppContext) {
    let (view, cx, _wire) = ready(cx);
    view.update(cx, |this, _| {
        list(
            this,
            &[("t1", None), ("box/t7", None), ("box/t8", Some("far"))],
        );
    });
    let name_it = "No link: give this terminal a name first".to_owned();
    // A machine this core added, and a session that is not connected.
    for pane in ["box/t7", "space-7\0t1"] {
        let id = row(HerdrKind::Herdr2, HOST, pane);
        assert_eq!(copy(&view, cx, &id), (name_it.clone(), None), "{pane:?}");
    }
    assert_eq!(
        link(&view, cx, &row(HerdrKind::Herdr2, HOST, "box/t8")),
        "yebisu://open?machine=private-core&terminal=far"
    );
}

/// Herdr 1 numbers its panes anew at each start, which its boot ID tells.
#[gpui::test]
fn issue_1826_a_herdr1_pane_is_held_to_its_boot(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    let pane = view.update(cx, |this, _| {
        this.setup.hosts = vec!["sandbox".into()];
        this.setup.loaded = true;
        crate::board::rows(&this.terminal.live)
            .into_iter()
            .find_map(|row| match row.target {
                crate::board::Target::Agent(pane) => Some(pane),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no pane"))
    });
    let id = row(HerdrKind::Herdr1, "sandbox", &pane);
    let url = link(&view, cx, &id);
    assert!(
        url.ends_with(&format!("&herdr={}", herdr_mark("boot-v1"))),
        "{url}"
    );
    assert_eq!(leads(&view, cx, &url), Ok(()));
    view.update(cx, |this, _| {
        let Some(mut shown) = snapshot(&this.terminal.live).cloned() else {
            panic!("no snapshot");
        };
        shown.boot_id = "boot-v2".into();
        this.terminal.live.snapshot = Some(Arc::new(shown));
        // Read at once: a poll would bring the old one back.
        let link = parse(&url).unwrap_or_else(|| panic!("{url}"));
        match this.find_deep_link(&link) {
            Found::Refused(reason) => assert!(reason.contains("started anew"), "{reason}"),
            _ => panic!("{url} still leads there"),
        }
    });
}

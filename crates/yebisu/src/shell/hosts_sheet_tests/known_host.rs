//! The Add and Edit sheets with a host that is known already, every button
//! tapped (docs/device-check.md, D5 and D9): a key that was trusted under
//! another address, and a new route for a host whose terminal is open.
use super::*;
use crate::{
    hosts::{
        pin_support::{K1, K2, Root, host_key, save_pinned},
        routes::published,
    },
    setup::fixture_jobs::Served,
    shell::add_host::AddHostStep,
    terminal_links::tests::{
        changes_peer::{Options, Peer},
        changes_scene::{install, ready, settle, shown_revision, wait},
    },
};
use gpui::{Bounds, Modifiers, Pixels, px, size};
use sheprd_client::protocol::ClientMessage;

const WORK_PRO: &str = "sh1@work-pro.home.local";
const ALIASED: &str = "sh1@100.126.36.47";
const ALIAS: &str = "-o BatchMode=yes -o HostKeyAlias=work-pro.home.local -o ConnectTimeout=10";
const JUMP: &str = "sh1@pro-dev.home.local";
const BOX: &str = "alex@box.home.local";
const VERIFIED: &str = "host-key-verified-Pinned host key verified";

fn drawn(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    cx.run_until_parked();
    cx.debug_bounds(selector.to_owned().leak())
}

fn tap(cx: &mut VisualTestContext, selector: &str) {
    let at = drawn(cx, selector).unwrap_or_else(|| panic!("{selector} is not drawn"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

fn ipad(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = window(cx);
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, _| {
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        // Host tests have no device key.
        this.shell.hosts_sheet.lines.source = Some(|_| Ok("restrict".into()));
    });
    (view, cx)
}

fn open(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    mode: SheetMode,
    host: &str,
    options: &str,
) {
    view.update(cx, |this, cx| this.hosts_open_add(mode, host, cx));
    cx.run_until_parked();
    let field = view.update(cx, |this, _| this.shell.hosts_sheet.options.clone());
    let field = field.unwrap_or_else(|| panic!("no SSH options field"));
    cx.update(|window, cx| {
        field.update(cx, |field, _| field.set_text(options.to_owned()));
        window.refresh();
    });
    cx.run_until_parked();
}

fn step(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> AddHostStep {
    view.update(cx, |this, _| {
        let session = this.shell.hosts_sheet.add.as_ref();
        session.unwrap_or_else(|| panic!("no sheet")).flow.step
    })
}

/// dc-ssh/D5.4 and D5.5: nobody is asked about a key that was trusted under
/// the first address, so the sheet names it: the words and the fingerprint
/// stand above the sign-in step. A key that nobody trusted, or that changed,
/// never gets them, and neither does one that was trusted just now.
#[gpui::test]
fn a_key_trusted_under_another_address_is_named_in_the_sheet(cx: &mut TestAppContext) {
    let root = Root::new("known-host").unwrap_or_else(|e| panic!("root: {e}"));
    let served = Served::new(root, K1);
    let file = |key: &str| {
        let key = host_key(key).unwrap_or_else(|e| panic!("key: {e}"));
        format!("{} {}", key.algorithm(), key.fingerprint())
    };
    let (view, cx) = ipad(cx);

    open(&view, cx, SheetMode::Add, WORK_PRO, "");
    tap(cx, "host-scan");
    assert_eq!(step(&view, cx), AddHostStep::Trust);
    // What the owner compared under the first address.
    let asked = format!("host-fingerprints-{}", file(K1));
    assert!(drawn(cx, &asked).is_some(), "Trust shows another key");
    assert!(drawn(cx, VERIFIED).is_none(), "dc-ssh/D5.4: before Trust");
    tap(cx, "host-trust");
    assert_eq!(step(&view, cx), AddHostStep::SignIn);
    assert!(drawn(cx, VERIFIED).is_none(), "dc-ssh/D5.4: after Trust");
    tap(cx, "hosts-add-cancel");

    open(&view, cx, SheetMode::Add, ALIASED, ALIAS);
    assert!(drawn(cx, VERIFIED).is_none(), "dc-ssh/D5.4: before Scan");
    tap(cx, "host-scan");
    assert_eq!(step(&view, cx), AddHostStep::SignIn);
    let words = drawn(cx, VERIFIED).unwrap_or_else(|| panic!("dc-ssh/D5.4: no words"));
    let key = drawn(cx, &format!("pinned-fingerprints-{}", file(K1)))
        .unwrap_or_else(|| panic!("dc-ssh/D5.5: not the fingerprint of the first address"));
    let body = drawn(cx, "add-host-body").unwrap_or_else(|| panic!("no sheet"));
    let sign_in = drawn(cx, "add-host-sign-in").unwrap_or_else(|| panic!("no step 3"));
    for (item, part) in [("D5.4", words), ("D5.5", key)] {
        assert!(body.contains(&part.origin), "dc-ssh/{item}: {part:?}");
        assert!(part.bottom() <= sign_in.top(), "dc-ssh/{item}: {part:?}");
    }
    tap(cx, "hosts-add-cancel");

    for (host, options) in [(ALIASED, ALIAS), (BOX, "")] {
        *served.0.offers.borrow_mut() = K2;
        open(&view, cx, SheetMode::Add, host, options);
        tap(cx, "host-scan");
        assert_ne!(step(&view, cx), AddHostStep::SignIn, "{host}");
        assert!(drawn(cx, VERIFIED).is_none(), "dc-ssh/D5.4: {host}");
        tap(cx, "hosts-add-cancel");
    }
}

/// What a host received that would end or begin a program there.
fn acts(peer: &Peer) -> Vec<ClientMessage> {
    peer.wire
        .try_iter()
        .filter(|message| {
            matches!(
                message,
                ClientMessage::ClientShellPaneInput { .. }
                    | ClientMessage::ClientShellEndpointRequest { .. }
            )
        })
        .collect()
}

/// dc-ssh/D9.1: Connect in the Edit sheet of a connected host ends its link
/// once and dials once, over the route that was just saved. The program in the
/// pane is the host's: it counted on meanwhile, and nothing asked it to end.
#[gpui::test]
fn connect_after_a_new_route_dials_once_over_it(cx: &mut TestAppContext) {
    const ITEM: &str = "dc-ssh/D9.1";
    let root = Root::new("new-route").unwrap_or_else(|e| panic!("root: {e}"));
    save_pinned(&root, &[(JUMP, K2), (BOX, K1)]).unwrap_or_else(|e| panic!("pins: {e}"));
    let saved = root.store().load_hosts();
    let saved = saved.unwrap_or_else(|e| panic!("hosts: {e}"));
    let _served = Served::new(root, K1);
    let (view, cx) = ipad(cx);
    view.update(cx, |this, _| {
        this.apply_setup_result(Ok(Reply::Hosts(saved, String::new())));
        // Listed as tried already, so that no test dials it.
        this.board.hidden.entry(JUMP.into()).or_default();
    });
    let options = Options {
        resizes: true,
        panes: true,
        ..Options::default()
    };
    let old = install(&view, cx, BOX, options.clone());
    let (generation, dials) = view.update(cx, |this, _| {
        let generation = this.terminal.link.generation;
        (generation, this.terminal.reconnect.begin(BOX.into()))
    });
    for _ in 0..3 {
        old.print();
    }
    settle(&view, cx);
    let _ = acts(&old);

    // The new connection meets the same program, which went on counting.
    let (client, new) = Peer::connect(options);
    new.begun();
    for _ in 0..5 {
        new.print();
    }
    view.update(cx, |this, _| this.terminal.test_client = Some(client));
    open(&view, cx, SheetMode::Edit, BOX, &format!("-J {JUMP}"));
    let _ = published::take();
    tap(cx, "host-scan");
    assert_eq!(step(&view, cx), AddHostStep::SignIn);
    let same = view.read_with(cx, |this, _| this.terminal.link.generation);
    assert_eq!(same, generation, "{ITEM}: the scan ended the link");
    assert!(published::take().is_empty(), "{ITEM}: saved before Connect");

    tap(cx, "hosts-add-connect");
    let routes = published::take();
    let routes = routes.last().unwrap_or_else(|| panic!("{ITEM}: no route"));
    let route = routes.iter().find(|(host, _)| host == BOX);
    let hops = route.map(|(_, spec)| spec.jumps().len());
    assert_eq!(hops, Some(1), "{ITEM}: the dial has no route over the jump");
    view.read_with(cx, |this, _| {
        assert!(
            !this.shell.hosts_sheet.visible(),
            "{ITEM}: the sheet stayed"
        );
        assert_ne!(
            this.terminal.link.generation, generation,
            "{ITEM}: the old link goes on"
        );
    });
    // Once the old reader is through; no other route came in between.
    wait(&view, cx, "dc-ssh/D9.1: not dialed", |this| {
        this.terminal.test_client.is_none()
    });
    assert!(published::take().is_empty(), "{ITEM}: another route");
    wait(&view, cx, "the new link shows nothing", |this| {
        ready(this) && shown_revision(this).is_some_and(|serial| serial > 5)
    });
    settle(&view, cx);
    let once = view.read_with(cx, |this, _| {
        this.terminal.reconnect.current(BOX, dials + 1)
    });
    assert!(once, "{ITEM}: not exactly one dial");
    for (name, peer) in [("old", &old), ("new", &new)] {
        let got = acts(peer);
        assert!(got.is_empty(), "{ITEM}: the {name} connection got {got:?}");
    }
    assert!(old.ended(), "{ITEM}: the old connection is still open");
}

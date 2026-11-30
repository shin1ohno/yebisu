//! Explicit page entry against two private SSH receivers. Opt in with P15_RECEIVING=1.
use crate::{
    app::Smoke,
    host_settings::{
        authority::{Retained, fixture_command, owner},
        receiving_support::{Peer, counted_key, enabled, hex, oracle},
        service::Service,
    },
    hosts::Store,
    p15_settings_view::{TEST_ROOT, editor::IoState},
    settings_pages::Page,
};
use gpui::{TestAppContext, VisualTestContext, px, size};
use herdr_ssh::ClientKey;
use std::{
    fs,
    time::{Duration, Instant},
};

pub(super) fn value<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{error:?}"),
    }
}
pub(super) fn set_root(root: Option<std::path::PathBuf>) {
    match TEST_ROOT.lock() {
        Ok(mut guard) => *guard = root,
        Err(error) => panic!("{error}"),
    }
}
pub(super) fn connect(peer: &Peer, key: &ClientKey, generation: u64) {
    let (credential_revision, trust_revision) = value(owner().revisions());
    owner().retain(Retained {
        host: peer.host.clone(),
        target: peer.target.clone(),
        key: key.clone(),
        pins: peer.pins.clone(),
        credential_revision,
        trust_revision,
    });
    assert!(owner().bind(&peer.host, generation));
}
pub(super) fn wait_draft(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        view.update(cx, |this, cx| this.poll_host_entry(cx));
        if view.update(cx, |this, _| {
            this.host_entry
                .draft
                .as_ref()
                .is_some_and(|draft| draft.state == IoState::Saved)
        }) {
            break;
        }
        assert!(Instant::now() < until, "entry did not load");
        cx.run_until_parked();
        std::thread::yield_now();
    }
}
pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let Some(bounds) = cx.debug_bounds(selector) else {
        panic!("missing control {selector}")
    };
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}
pub(super) fn read_via_controls(
    view: &gpui::Entity<Smoke>,
    cx: &mut VisualTestContext,
    peer: &Peer,
    path: &str,
    detail: &str,
) {
    wait_draft(view, cx);
    let before = peer.count("exec");
    click(cx, "host-settings-path");
    cx.simulate_input(path);
    cx.run_until_parked();
    assert_eq!(peer.count("exec"), before, "editing must not read");
    click(cx, "host-settings-approval");
    assert_eq!(peer.count("exec"), before, "approval toggle must not read");
    click(cx, "host-settings-save");
    let until = Instant::now() + Duration::from_secs(40);
    loop {
        view.update(cx, |this, cx| this.poll_host_entry(cx));
        cx.run_until_parked();
        if view.update(cx, |this, _| {
            this.host_settings_status().1.detail.as_deref() == Some(detail)
        }) {
            break;
        }
        assert!(
            Instant::now() < until,
            "no completed value: {:?}",
            view.update(cx, |this, _| this.host_settings_status())
        );
        std::thread::yield_now();
    }
    assert_eq!(peer.count("exec"), before + 1);
}

#[gpui::test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn explicit_entry_reads_each_peers_own_file_once(cx: &mut TestAppContext) {
    assert!(enabled());
    let (key_a, signer_a) = value(counted_key(41, Duration::ZERO));
    let (key_b, signer_b) = value(counted_key(42, Duration::ZERO));
    let mut a = value(Peer::start("entry-page-a", &key_a));
    let mut b = value(Peer::start("entry-page-b", &key_b));
    a.signer = Some(signer_a);
    b.signer = Some(signer_b);
    let path_a = a.files().join("config.toml");
    let path_b = b.files().join("config.toml");
    value(fs::write(&path_a, b"[experimental]\npane_history = true\n"));
    value(fs::write(
        &path_b,
        b"[experimental]\npane_history = false\n",
    ));
    let before_a = value(a.snapshot());
    let before_b = value(b.snapshot());
    let root = std::env::temp_dir().join(format!("p15-entry-page-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    value(store.save_with_name(&a.host, None));
    value(store.save_with_name(&b.host, None));
    set_root(Some(root.clone()));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(1000.)));
    let generation = view.update(cx, |this, _| {
        this.terminal.reconnect.target = a.host.clone();
        this.terminal.live.connected = true;
        this.settings_page = Page::Appearance;
        this.terminal.link.generation
    });
    connect(&a, &key_a, generation);
    click(cx, "open-settings");
    wait_draft(&view, cx);
    assert_eq!(a.count("exec"), 0, "opening must not read");
    let path_a = path_a.display().to_string();
    read_via_controls(&view, cx, &a, &path_a, "experimental.pane_history = true");
    let expected_a = vec![hex(&value(fixture_command(&path_a)))];
    value(oracle(&a, &before_a, &expected_a));
    owner().bump_trust();
    view.update(cx, |this, _| {
        let shown = this.host_settings_status().1;
        assert_eq!(shown.detail, None);
        assert!(
            !super::host_settings_texts(&shown)
                .iter()
                .any(|text| text.contains("pane_history"))
        );
    });
    connect(&b, &key_b, generation);
    view.update(cx, |this, cx| {
        this.terminal.reconnect.target = b.host.clone();
        this.open_host_entry(cx);
    });
    wait_draft(&view, cx);
    assert_eq!(b.count("exec"), 0, "opening second host must not read");
    assert_eq!(
        view.update(cx, |this, _| this.host_settings_status().1.detail),
        None
    );
    let path_b = path_b.display().to_string();
    read_via_controls(&view, cx, &b, &path_b, "experimental.pane_history = false");
    let expected_b = vec![hex(&value(fixture_command(&path_b)))];
    value(oracle(&b, &before_b, &expected_b));
    assert_eq!(a.count("exec"), 1);
    set_root(None);
    let _ = fs::remove_dir_all(root);
    Service::global().cancel();
}

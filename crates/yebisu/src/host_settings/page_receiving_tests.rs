//! The real Appearance page, opened by clicks, reading the settings file of
//! two controlled private peers over real SSH. Opt-in: `P15_RECEIVING=1`.
use crate::{
    app::Smoke,
    host_settings::{
        authority::{Retained, owner},
        receiving_support::{Peer, enabled},
        test_support::software_key,
    },
    hosts::{SettingsFile, Store},
    p15_settings_view::TEST_ROOT,
    settings::SettingsHost,
};
use gpui::{TestAppContext, VisualTestContext, px, size};
use herdr_ssh::ClientKey;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

const ON: &str = "experimental.pane_history = true";
const OFF: &str = "experimental.pane_history = false";

fn connect(peer: &Peer, key: &ClientKey, generation: u64) {
    owner().retain(Retained {
        host: peer.host.clone(),
        target: peer.target.clone(),
        key: key.clone(),
        pins: peer.pins.clone(),
        credential_revision: 0,
        trust_revision: 0,
    });
    assert!(owner().bind(&peer.host, generation), "bind refused");
}

fn detail(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.update(cx, |this, _| this.host_settings_status().1.detail)
}

/// Parks the foreground until the page shows `want`, for at most 40 s.
fn show(view: &gpui::Entity<Smoke>, cx: &mut VisualTestContext, want: &str) {
    let until = Instant::now() + Duration::from_secs(40);
    loop {
        cx.run_until_parked();
        if detail(view, cx).as_deref() == Some(want) {
            return;
        }
        assert!(
            Instant::now() < until,
            "the page never showed {want}: {:?}",
            view.update(cx, |this, _| this.host_settings_status())
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui::test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn the_appearance_page_shows_each_controlled_peers_own_file(cx: &mut TestAppContext) {
    assert!(
        enabled(),
        "set P15_RECEIVING=1 to start private sshd receivers"
    );
    let key = software_key(41);
    let a = Peer::start("page-a", &key).unwrap_or_else(|e| panic!("{e}"));
    let b = Peer::start("page-b", &key).unwrap_or_else(|e| panic!("{e}"));
    let entry = |peer: &Peer, text: &str| -> SettingsFile {
        let path = peer.files().join("config.toml");
        fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
        SettingsFile {
            path: path.display().to_string(),
            reader_approved: true,
        }
    };
    let root: PathBuf = std::env::temp_dir().join(format!("p15-page-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    let file_a = entry(&a, "[experimental]\npane_history = true\n");
    let file_b = entry(&b, "[experimental]\npane_history = false\n");
    for (peer, file) in [(&a, &file_a), (&b, &file_b)] {
        if let Err(error) = store.save_with_name(&peer.host, None) {
            panic!("{error}");
        }
        let token = match store.load_settings_file(&peer.host) {
            Ok((token, _)) => token,
            Err(error) => panic!("{error}"),
        };
        store
            .set_settings_file(&token, file)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    *TEST_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(root.clone());

    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    view.update(cx, |this, _| {
        this.settings = Some(SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}")));
    });
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    let generation = view.update(cx, |this, _| this.terminal.link.generation);
    connect(&a, &key, generation);
    view.update(cx, |this, _| {
        this.terminal.reconnect.target = a.host.clone();
        this.terminal.live.connected = true;
    });
    cx.run_until_parked();
    let open = cx
        .debug_bounds("open-settings")
        .unwrap_or_else(|| panic!("settings entry"));
    cx.simulate_click(open.center(), Default::default());
    cx.run_until_parked();
    let page = cx
        .debug_bounds("settings-page-appearance")
        .unwrap_or_else(|| panic!("appearance route"));
    cx.simulate_click(page.center(), Default::default());

    show(&view, cx, ON);
    let (shown, display) = view.update(cx, |this, _| this.host_settings_status());
    assert_eq!(shown, a.host);
    assert_eq!(display.path, format!("File: {}", file_a.path));
    assert_eq!(display.status, "Read-only snapshot of the file");

    // The owner connects to the second peer; the page must never show the
    // first peer's value for it, and ends with the second peer's own.
    connect(&b, &key, generation);
    view.update(cx, |this, cx| {
        this.terminal.reconnect.target = b.host.clone();
        this.begin_host_settings_read(cx);
    });
    let until = Instant::now() + Duration::from_secs(40);
    while detail(&view, cx).as_deref() != Some(OFF) {
        cx.run_until_parked();
        assert_ne!(
            detail(&view, cx).as_deref(),
            Some(ON),
            "the page showed the other host's file"
        );
        assert!(Instant::now() < until, "the second host never answered");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (shown, display) = view.update(cx, |this, _| this.host_settings_status());
    assert_eq!(shown, b.host);
    assert_eq!(display.path, format!("File: {}", file_b.path));
    assert!(cx.debug_bounds("host-settings-status").is_some());

    // One exec per read, one per peer; nothing on either peer changed.
    assert_eq!(a.count("exec"), 1);
    assert_eq!(b.count("exec"), 1);
    *TEST_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let _ = fs::remove_dir_all(&root);
}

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
        resolved: crate::host_settings::test_support::direct(
            peer.target.clone(),
            peer.pins.clone(),
        ),
        key: key.clone(),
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
fn qa_publisher_forgets_completed_value_after_each_invalidation(cx: &mut TestAppContext) {
    assert!(enabled());
    const CASE: &str = "YEBISU_QA_RETIRE_CASE";
    if std::env::var_os(CASE).is_none() {
        for case in ["close", "page", "host", "delete", "trust", "key"] {
            let executable = value(std::env::current_exe());
            let status = value(std::process::Command::new(executable)
                .arg("--exact")
                .arg("p15_settings_view::host_settings_receiving_tests::qa_publisher_forgets_completed_value_after_each_invalidation")
                .arg("--ignored")
                .env(CASE, case)
                .status());
            assert!(status.success(), "{case}");
        }
        return;
    }
    super::qa::enable_test_publisher(true);
    let selected = value(std::env::var(CASE));
    let case = selected.as_str();
    let (key, signer) = value(counted_key(81, Duration::ZERO));
    let mut peer = value(Peer::start(&format!("qa-retire-{case}"), &key));
    peer.signer = Some(signer);
    let path = peer.files().join("config.toml");
    value(fs::write(&path, b"[experimental]\npane_history = true\n"));
    let root = std::env::temp_dir().join(format!("p15-qa-retire-{case}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    value(store.save_with_name(&peer.host, None));
    set_root(Some(root.clone()));
    let (view, window) = cx.add_window_view(|_, cx| Smoke::new(cx));
    window.simulate_resize(size(px(1100.), px(1000.)));
    let generation = view.update(window, |this, _| {
        this.terminal.reconnect.target = peer.host.clone();
        this.terminal.live.connected = true;
        this.settings_page = Page::Appearance;
        this.terminal.link.generation
    });
    connect(&peer, &key, generation);
    click(window, "open-settings");
    let path = path.display().to_string();
    read_via_controls(
        &view,
        window,
        &peer,
        &path,
        "experimental.pane_history = true",
    );
    view.update(window, |_, cx| cx.notify());
    window.run_until_parked();
    let Some((_, before)) = crate::qa_ax::layer::published() else {
        panic!("QA publisher")
    };
    let before = crate::qa_ax::layer::state_json(&before, None);
    assert!(
        before.contains(&peer.host)
            && before.contains(&path)
            && before.contains("experimental.pane_history = true"),
        "{case}: {before}"
    );
    view.update(window, |this, cx| {
        match case {
            "close" => this.settings_modal = false,
            "page" => this.settings_page = Page::Fonts,
            "host" => this.terminal.reconnect.target = "other@invalid".into(),
            "delete" => {
                value(store.delete(&peer.host, None));
            }
            "trust" => owner().bump_trust(),
            "key" => owner().bump_credential(),
            _ => unreachable!(),
        }
        cx.notify();
    });
    window.run_until_parked();
    let Some((_, after)) = crate::qa_ax::layer::published() else {
        panic!("QA publisher")
    };
    let line = after.fields.get("settings_host_line");
    let texts = after.fields.get("settings_host_texts");
    let receipt = format!("{line:?}{texts:?}");
    assert!(
        !receipt.contains(&peer.host)
            && !receipt.contains(&path)
            && !receipt.contains("experimental.pane_history = true"),
        "{case}: {receipt}"
    );
    Service::global().cancel();
    set_root(None);
    let _ = fs::remove_dir_all(root);
    super::qa::enable_test_publisher(false);
}

#[gpui::test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn rejected_input_during_pending_save_never_dispatches_again(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    use std::sync::atomic::Ordering;
    const CHILD: &str = "YEBISU_INVALID_SAVE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        for input in ["newline", "oversize"] {
            let status = value(std::process::Command::new(value(std::env::current_exe()))
                .arg("--exact")
                .arg("p15_settings_view::host_settings_receiving_tests::rejected_input_during_pending_save_never_dispatches_again")
                .arg("--ignored")
                .env(CHILD, input)
                .status());
            assert!(status.success(), "{input}");
        }
        return;
    }
    assert!(enabled());
    let (key, signer) = value(counted_key(82, Duration::ZERO));
    let mut peer = value(Peer::start("invalid-during-save", &key));
    peer.signer = Some(signer);
    let path = peer.files().join("config.toml");
    value(fs::write(&path, b"[experimental]\npane_history = true\n"));
    let root = std::env::temp_dir().join(format!("p15-invalid-save-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    value(store.save_with_name(&peer.host, None));
    set_root(Some(root.clone()));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(1000.)));
    let generation = view.update(cx, |this, _| {
        this.terminal.reconnect.target = peer.host.clone();
        this.terminal.live.connected = true;
        this.settings_page = Page::Appearance;
        this.terminal.link.generation
    });
    connect(&peer, &key, generation);
    click(cx, "open-settings");
    let path = path.display().to_string();
    read_via_controls(&view, cx, &peer, &path, "experimental.pane_history = true");
    let before = peer.count("exec");
    let intents = view.update(cx, |this, _| this.host_entry_read_count);
    let next_path = format!("{path}.next");
    value(fs::write(
        &next_path,
        b"[experimental]\npane_history = false\n",
    ));
    let (field, focus) = view.update(cx, |this, _| {
        (this.host_entry_field.clone(), this.host_entry_focus.clone())
    });
    let (Some(field), Some(focus)) = (field, focus) else {
        panic!("path field")
    };
    cx.update(|window, cx| {
        focus.focus(window, cx);
        field.update(cx, |field, cx| {
            field.replace_text_in_range(
                Some(0..path.encode_utf16().count()),
                &next_path,
                window,
                cx,
            )
        });
    });
    cx.run_until_parked();
    assert!(view.update(cx, |this, _| {
        this.host_entry
            .draft
            .as_ref()
            .is_some_and(|d| d.path == next_path)
    }));
    super::worker::PAUSE_SAVE.store(true, Ordering::Release);
    click(cx, "host-settings-save");
    assert!(view.update(cx, |this, _| {
        this.host_entry
            .draft
            .as_ref()
            .is_some_and(|d| d.state == IoState::Saving)
    }));
    let until = Instant::now() + Duration::from_secs(5);
    while !super::worker::SAVE_PAUSED.load(Ordering::Acquire) {
        assert!(Instant::now() < until, "save did not reach the pause");
        std::thread::yield_now();
    }
    let Some(save_identity) = view.update(cx, |this, _| this.host_entry.pending_save()) else {
        panic!("save was not pending")
    };
    let text = if std::env::var(CHILD).ok().as_deref() == Some("oversize") {
        "x".repeat(4097)
    } else {
        "rejected\ninput".to_owned()
    };
    cx.update(|window, cx| {
        focus.focus(window, cx);
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, &text, window, cx)
        });
    });
    cx.run_until_parked();
    assert!(view.update(cx, |this, _| this.host_entry_invalid));
    assert!(
        view.update(cx, |this, _| {
            this.host_entry.pending_save().as_ref() == Some(&save_identity)
                && !this.host_entry.save_completed(&save_identity)
        }),
        "save completed before its gate was released"
    );
    super::worker::PAUSE_SAVE.store(false, Ordering::Release);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        view.update(cx, |this, _| value(this.host_entry.poll()));
        if view.update(cx, |this, _| this.host_entry.save_completed(&save_identity)) {
            break;
        }
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    view.update(cx, |this, cx| {
        assert!(this.host_entry.pending_save().is_none());
        assert!(
            this.host_entry.ready_read.is_none(),
            "save completion revived the read intent"
        );
        this.poll_host_entry(cx);
    });
    let saved = value(store.load_settings_file(&peer.host)).1;
    assert!(saved.is_some_and(|file| file.path == next_path && file.reader_approved));
    assert_eq!(peer.count("exec"), before);
    view.update(cx, |this, _| {
        assert_eq!(
            this.host_entry_read_count, intents,
            "rejected input dispatched a read"
        );
        assert!(this.host_entry.ready_read.is_none());
        assert_eq!(this.host_settings_status().1.detail, None);
    });
    Service::global().cancel();
    set_root(None);
    let _ = fs::remove_dir_all(root);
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

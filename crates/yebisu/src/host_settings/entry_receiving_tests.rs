//! Host-only in-flight invalidation against delayed private SSH receivers.
use super::host_settings_receiving_tests::{
    click, connect, read_via_controls, set_root, value, wait_draft,
};
use crate::{
    app::Smoke,
    host_settings::{
        authority::{fixture_command, owner},
        receiving_support::{Peer, counted_key, enabled, hex, oracle},
        service::Service,
    },
    hosts::Store,
    settings_pages::Page,
};
use gpui::{TestAppContext, px, size};
use std::{
    fs,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn wall_time() -> f64 {
    value(SystemTime::now().duration_since(UNIX_EPOCH)).as_secs_f64()
}
fn event_time(peer: &Peer, event: &str, index: usize) -> Option<f64> {
    peer.records()
        .iter()
        .filter(|record| record["event"] == event)
        .nth(index)
        .and_then(|record| record["t"].as_f64())
}
fn wait_exec(peer: &Peer, count: usize) -> f64 {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if peer.count("exec") >= count {
            return match event_time(peer, "exec", count - 1) {
                Some(time) => time,
                None => panic!("exec timestamp missing"),
            };
        }
        assert!(Instant::now() < until, "no accepted exec");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn run_invalidation(
    cx: &mut TestAppContext,
    label: &str,
    bump: fn(&crate::host_settings::authority::Owner),
    seed: u8,
) {
    let (key, signer) = value(counted_key(seed, Duration::ZERO));
    let mut peer = value(Peer::start(label, &key));
    peer.signer = Some(signer);
    eprintln!("{label} receiver_dir={}", peer.dir.display());
    value(peer.set_mode("slow:18"));
    let path = peer.files().join("config.toml");
    value(fs::write(&path, b"[experimental]\npane_history = true\n"));
    let before = value(peer.snapshot());
    let root =
        std::env::temp_dir().join(format!("p15-entry-inflight-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    value((Store { root: root.clone() }).save_with_name(&peer.host, None));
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
    wait_draft(&view, cx);
    let path = path.display().to_string();
    read_via_controls(&view, cx, &peer, &path, "experimental.pane_history = true");
    let first_exec = match event_time(&peer, "exec", 0) {
        Some(time) => time,
        None => panic!("calibration exec missing"),
    };
    let first_run = match event_time(&peer, "run", 0) {
        Some(time) => time,
        None => panic!("calibration run missing"),
    };
    assert!(
        first_run - first_exec >= 17.0,
        "fixture did not delay its natural completion"
    );
    let command = hex(&value(fixture_command(&path)));
    value(oracle(&peer, &before, std::slice::from_ref(&command)));
    click(cx, "host-settings-read-again");
    view.update(cx, |this, cx| this.poll_host_entry(cx));
    let accepted = wait_exec(&peer, 2);
    assert!(
        Service::global().status(Instant::now()).loading(),
        "page must still be loading"
    );
    assert!(
        wall_time() - accepted <= 3.0,
        "insufficient delay remains for cancellation observation"
    );
    assert!(view.update(cx, |this, _| this.settings_modal
        && this.settings_page == Page::Appearance));
    bump(owner());
    view.update(cx, |this, _| {
        let shown = this.host_settings_status().1;
        assert_eq!(shown.detail, None);
        assert!(
            !super::host_settings_texts(&shown)
                .iter()
                .any(|text| text.contains("pane_history"))
        );
    });
    let local_deadline = Instant::now() + Duration::from_secs(14);
    while Service::global().status(Instant::now()).loading() {
        assert!(
            Instant::now() < local_deadline,
            "local service did not settle before 14 seconds"
        );
        assert!(
            wall_time() < accepted + 18.0,
            "receiver could have completed naturally"
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    let settled = wall_time();
    assert!(
        settled < accepted + 18.0,
        "settlement occurred after natural completion"
    );
    eprintln!(
        "{label} accepted={accepted:.3} local_settled={settled:.3} natural_after={:.3}",
        accepted + 18.0
    );
    click(cx, "host-settings-read-again");
    view.update(cx, |this, cx| this.poll_host_entry(cx));
    let remote_deadline = Instant::now() + Duration::from_secs(25);
    while peer.count("end") < 2 && peer.count("signal") == 0 {
        assert!(
            Instant::now() < remote_deadline,
            "receiver end or signal not observed"
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    while wall_time() < accepted + 20.0 {
        assert!(Instant::now() < remote_deadline);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!("{label} observed_until={:.3}", wall_time());
    assert_eq!(
        peer.count("exec"),
        2,
        "stale authority dispatched a further exec"
    );
    assert_eq!(peer.execs(), vec![command.clone(), command]);
    view.update(cx, |this, _| {
        let shown = this.host_settings_status().1;
        assert_eq!(shown.detail, None);
        assert!(
            !super::host_settings_texts(&shown)
                .iter()
                .any(|text| text.contains("pane_history"))
        );
    });
    assert_eq!(value(peer.snapshot()), before);
    eprintln!(
        "{label} receiver_end={} receiver_signal={} execs={}",
        peer.count("end"),
        peer.count("signal"),
        peer.count("exec")
    );
    set_root(None);
    view.update(cx, |this, cx| this.retire_host_entry(cx));
    let _ = fs::remove_dir_all(root);
}

#[gpui::test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn real_ssh_inflight_trust_and_credential_invalidation(cx: &mut TestAppContext) {
    assert!(enabled());
    run_invalidation(
        cx,
        "trust",
        crate::host_settings::authority::Owner::bump_trust,
        55,
    );
    run_invalidation(
        cx,
        "credential",
        crate::host_settings::authority::Owner::bump_credential,
        56,
    );
}

fn run_page_invalidation(cx: &mut TestAppContext, case: &str, seed: u8) {
    let (key, signer) = value(counted_key(seed, Duration::ZERO));
    let mut peer = value(Peer::start(case, &key));
    peer.signer = Some(signer);
    value(peer.set_mode("slow:3"));
    let path = peer.files().join("config.toml");
    value(fs::write(&path, b"[experimental]\npane_history = true\n"));
    let root = std::env::temp_dir().join(format!("p15-entry-page-{case}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    value(store.save_with_name(&peer.host, None));
    value(store.save_with_name("other@127.0.0.1:2222", None));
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
    wait_draft(&view, cx);
    click(cx, "host-settings-path");
    cx.simulate_input(&path.display().to_string());
    cx.run_until_parked();
    click(cx, "host-settings-approval");
    click(cx, "host-settings-save");
    view.update(cx, |this, cx| this.poll_host_entry(cx));
    let until = Instant::now() + Duration::from_secs(10);
    while peer.count("exec") == 0 {
        view.update(cx, |this, cx| this.poll_host_entry(cx));
        assert!(Instant::now() < until, "explicit read never reached peer");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(Service::global().status(Instant::now()).loading());
    match case {
        "off" => click(cx, "host-settings-approval"),
        "path" => {
            click(cx, "host-settings-path");
            cx.simulate_keystrokes("cmd-a");
            cx.simulate_input("/tmp/new-path");
        }
        "close" => {
            click(cx, "settings-close");
            click(cx, "open-settings");
        }
        "host" => view.update(cx, |this, cx| {
            this.terminal.reconnect.target = "other@127.0.0.1:2222".into();
            this.open_host_entry(cx);
        }),
        _ => panic!("unknown case"),
    }
    let until = Instant::now() + Duration::from_secs(10);
    while peer.count("end") == 0 && peer.count("signal") == 0 {
        view.update(cx, |this, cx| this.poll_host_entry(cx));
        assert!(Instant::now() < until, "receiver did not end");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    view.update(cx, |this, cx| {
        this.poll_host_entry(cx);
        let shown = this.host_settings_status().1;
        assert_eq!(shown.detail, None, "{case}");
        assert!(
            !super::host_settings_texts(&shown)
                .iter()
                .any(|text| text.contains("pane_history"))
        );
    });
    assert_eq!(peer.count("exec"), 1, "{case} caused another exec");
    set_root(None);
    view.update(cx, |this, cx| this.retire_host_entry(cx));
    let _ = fs::remove_dir_all(root);
}

#[gpui::test]
#[ignore = "starts private sshd receivers; set P15_RECEIVING=1"]
fn real_ssh_off_edit_close_and_host_switch_retire_reads(cx: &mut TestAppContext) {
    assert!(enabled());
    for (case, seed) in [("off", 60), ("path", 61), ("close", 62), ("host", 63)] {
        run_page_invalidation(cx, case, seed);
    }
}

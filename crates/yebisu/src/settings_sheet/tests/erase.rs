//! #269 on the Hosts and keys page: nothing goes before the question is
//! answered, and the answer closes the connection and erases.
use crate::{
    app::Smoke,
    hosts::Store,
    palette::tests::support::connected,
    settings::{
        SettingsHost,
        key_ops::{Failure, Owner, Provider},
    },
    settings_pages::Page,
    shell::close_ask::tests::{bounds, draw, tap, tap_at},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Key {
    erases: AtomicUsize,
    reads: AtomicUsize,
    replaces: AtomicUsize,
}

impl Provider for Key {
    fn injected(&self) -> bool {
        true
    }
    fn supported(&self) -> bool {
        true
    }
    fn read_or_initialize(&self) -> Result<String, Failure> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok("restrict ssh-ed25519 RkFLRV9QVUJMSUNfS0VZX1NFTlRJTkVM herdr-ipad-injected".into())
    }
    fn replace(&self) -> Result<String, Failure> {
        self.replaces.fetch_add(1, Ordering::SeqCst);
        Err(Failure::Provider)
    }
    fn erase(&self) -> Result<(), Failure> {
        self.erases.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&Smoke) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        ready(this)
    }) {
        assert!(Instant::now() < end, "{what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
    draw(view, cx);
}

/// Every file under `root`: the saved hosts, their pins and the layouts.
/// The settings file is the app's to write at any time.
fn files(root: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut found = std::collections::BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap_or_else(|e| panic!("{e}")) {
            let path = entry.unwrap_or_else(|e| panic!("{e}")).path();
            if path.is_dir() {
                folders.push(path);
            } else if !path.to_string_lossy().contains("yebisu-settings") {
                let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{e}"));
                found.insert(path, bytes);
            }
        }
    }
    found
}

#[gpui::test]
fn issue_269_cancel_changes_nothing_and_erase_forgets(cx: &mut TestAppContext) {
    // The host the fixture connects to is the one saved.
    const HOST: &str = "sandbox";
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/erase-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("ssh")).unwrap_or_else(|e| panic!("{e}"));
    let store = Store { root: root.clone() };
    store
        .save_with_name("me@sandbox", None)
        .unwrap_or_else(|e| panic!("{e}"));
    // A trusted host key and a Herdr 2 layout of the host.
    let pin = "sandbox ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHooS6ZFNGKNoEEPg0yvrG/ZYGJxNIk98w7H1XHhFMkt\n";
    std::fs::write(root.join("ssh/known_hosts"), pin).unwrap_or_else(|e| panic!("{e}"));
    let hex: String = "me@sandbox".bytes().map(|b| format!("{b:02x}")).collect();
    let layout = root.join(format!("herdr2/core-{hex}-default.json"));
    std::fs::create_dir_all(root.join("herdr2")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&layout, "{}").unwrap_or_else(|e| panic!("{e}"));
    let before = files(&root);
    assert!(before.len() >= 3, "{before:?}");
    let (view, cx, _wire) = connected(cx, false);
    let key = Arc::new(Key::default());
    let (logs, _records) = std::sync::mpsc::sync_channel(256);
    view.update(cx, |this, _| {
        let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
        host.keys = Owner::new(key.clone());
        host.erase.root = Some(root.clone());
        this.settings = Some(host);
        this.observation = crate::observation::Observation::injected(logs);
        this.setup.hosts = vec![HOST.into()];
        this.setup.loaded = true;
        this.settings_page = Page::DeviceKey;
    });
    until(&view, cx, "settings", |this| {
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    });
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    let idle = |this: &Smoke| {
        this.settings
            .as_ref()
            .is_some_and(|h| h.keys.line().is_some())
    };
    until(&view, cx, "the key", idle);

    let here = |cx: &mut VisualTestContext| {
        let still = view.read_with(cx, |this, _| {
            this.terminal.live.connected && this.setup.hosts == [HOST]
        });
        assert!(files(&root) == before, "a file changed unasked");
        assert_eq!(key.reads.load(Ordering::SeqCst), 1, "the page's own read");
        assert_eq!(key.replaces.load(Ordering::SeqCst), 0);
        assert_eq!(key.erases.load(Ordering::SeqCst), 0);
        assert!(still, "the connection closed unasked");
    };
    // It names what goes, and two quick taps on the button only ask.
    let asked = super::question(&[HOST.to_owned(), "other@mac".to_owned()]).join("\n");
    for part in [
        "SSH key",
        "sandbox, other@mac",
        "host key",
        "cannot be undone",
    ] {
        assert!(asked.contains(part), "{asked}");
    }
    draw(&view, cx);
    let at = bounds(cx, "settings-erase")
        .unwrap_or_else(|| panic!("no erase button"))
        .center();
    tap_at(cx, at);
    tap_at(cx, at);
    draw(&view, cx);
    here(cx);
    cx.simulate_keystrokes("enter");
    draw(&view, cx);
    here(cx);
    tap(&view, cx, "settings-erase-cancel");
    // Cancel and Escape take the question back; the sheet stays.
    tap(&view, cx, "settings-erase");
    assert!(bounds(cx, "settings-erase-confirm").is_some());
    here(cx);
    tap(&view, cx, "settings-erase-cancel");
    assert!(bounds(cx, "settings-erase-confirm").is_none());
    tap(&view, cx, "settings-erase");
    cx.simulate_keystrokes("escape");
    draw(&view, cx);
    assert!(bounds(cx, "settings-erase-confirm").is_none());
    assert!(view.read_with(cx, |this, _| this.settings_modal));
    here(cx);

    // A question left open is gone when the sheet opens again.
    tap(&view, cx, "settings-erase");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.end_settings_modal(window, cx);
            this.begin_settings_modal(window, cx);
        });
    });
    until(&view, cx, "the key again", idle);
    assert!(bounds(cx, "settings-erase-confirm").is_none());
    assert!(files(&root) == before);

    tap(&view, cx, "settings-erase");
    tap(&view, cx, "settings-erase-confirm");
    until(&view, cx, "the erase", |this| !this.setup.busy);
    assert_eq!(key.erases.load(Ordering::SeqCst), 1);
    let left = store.load_hosts().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(left.targets, [""; 0]);
    assert!(!layout.exists());
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup.hosts, [""; 0]);
        assert!(!this.host_connected(HOST), "the connection stayed open");
        assert!(!this.terminal.open);
        let keys = this
            .settings
            .as_ref()
            .map(|host| host.keys.line().is_none());
        assert_eq!(keys, Some(true), "the erased key is still shown");
        let Some(crate::settings::erase::Step::Done(lines)) =
            this.settings.as_ref().map(|host| &host.erase.step)
        else {
            panic!("no result");
        };
        assert!(
            lines.iter().any(|line| line.contains("me@sandbox")),
            "{lines:?}"
        );
    });
    let _ = std::fs::remove_dir_all(root);
}

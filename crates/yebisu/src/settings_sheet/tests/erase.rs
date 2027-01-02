//! #269 on the Hosts and keys page: nothing goes before the question is
//! answered, and the answer closes the connection and erases.
use crate::{
    app::Smoke,
    hosts::Store,
    palette::tests::support::{Wire, connected},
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

/// The host the fixture connects to.
const HOST: &str = "sandbox";
/// The host saved on disk.
const SAVED: &str = "me@sandbox";

fn store(name: &str) -> Store {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/erase-page-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("ssh")).unwrap_or_else(|e| panic!("{e}"));
    let store = Store { root };
    store
        .save_with_name(SAVED, None)
        .unwrap_or_else(|e| panic!("{e}"));
    store
}

/// The peer's end, and the log without which no key is touched.
type Held = (Wire, std::sync::mpsc::Receiver<serde_json::Value>);

/// The Hosts and keys page over a connected terminal, with the key read and
/// `listed` as the hosts the app shows.
fn page<'a>(
    cx: &'a mut TestAppContext,
    store: &Store,
    listed: &[&str],
) -> (Entity<Smoke>, &'a mut VisualTestContext, Arc<Key>, Held) {
    let (view, cx, wire) = connected(cx, false);
    let key = Arc::new(Key::default());
    let (logs, records) = std::sync::mpsc::sync_channel(256);
    view.update(cx, |this, _| {
        let mut host = SettingsHost::open(store.root.clone()).unwrap_or_else(|e| panic!("{e}"));
        host.keys = Owner::new(key.clone());
        host.erase.root = Some(store.root.clone());
        this.settings = Some(host);
        this.observation = crate::observation::Observation::injected(logs);
        this.setup.hosts = listed.iter().map(|host| (*host).to_owned()).collect();
        this.setup.loaded = true;
        this.settings_page = Page::DeviceKey;
    });
    until(&view, cx, "settings", |this| {
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    });
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    until(&view, cx, "the key", idle);
    (view, cx, key, (wire, records))
}

fn idle(this: &Smoke) -> bool {
    this.settings
        .as_ref()
        .is_some_and(|h| h.keys.line().is_some())
}

fn reopen(this: &mut Smoke, window: &mut gpui::Window, cx: &mut gpui::Context<Smoke>) {
    this.end_settings_modal(window, cx);
    this.begin_settings_modal(window, cx);
}

fn result(this: &Smoke) -> Vec<String> {
    match this.settings.as_ref().map(|host| &host.erase.step) {
        Some(crate::settings::erase::Step::Done(lines)) => lines.clone(),
        other => panic!("no result: {other:?}"),
    }
}

/// The page opened again while the erase still runs must not read the key:
/// the read would show, or make, a key that is about to go.
#[gpui::test]
fn issue_269_a_page_opened_during_the_erase_reads_no_key(cx: &mut TestAppContext) {
    let store = store("running");
    let (view, cx, key, _held) = page(cx, &store, &[HOST, SAVED]);
    tap(&view, cx, "settings-erase");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.confirm_erase(cx);
            assert!(this.setup.busy, "the erase did not start");
            reopen(this, window, cx);
            this.read_device_key(cx);
            // A second answer to the question changes nothing.
            this.confirm_erase(cx);
        });
    });
    until(&view, cx, "the erase", |this| !this.setup.busy);
    std::thread::sleep(Duration::from_millis(50));
    until(&view, cx, "the page", |_| true);
    assert_eq!(key.erases.load(Ordering::SeqCst), 1);
    assert_eq!(key.reads.load(Ordering::SeqCst), 1, "only the page's first");
    assert!(
        !view.read_with(cx, |this, _| idle(this)),
        "an old key shows"
    );
    // Opened once more, the page has a new key to show.
    cx.update(|window, cx| view.update(cx, |this, cx| reopen(this, window, cx)));
    until(&view, cx, "a new key", idle);
    let _ = std::fs::remove_dir_all(&store.root);
}

/// A host the question did not name stays: the list may have failed to load,
/// or changed since.
#[gpui::test]
fn issue_269_only_the_hosts_the_question_named_are_erased(cx: &mut TestAppContext) {
    let store = store("unnamed");
    let (view, cx, key, _held) = page(cx, &store, &[HOST]);
    let before = files(&store.root);
    tap(&view, cx, "settings-erase");
    tap(&view, cx, "settings-erase-confirm");
    until(&view, cx, "the answer", |this| !this.setup.busy);
    assert!(files(&store.root) == before, "an unnamed host went");
    assert_eq!(key.erases.load(Ordering::SeqCst), 0);
    let text = view.read_with(cx, |this, _| result(this)).join("\n");
    assert!(
        text.contains("Nothing was erased") && text.contains(SAVED),
        "{text}"
    );
    // The question now names it, and the answer counts.
    assert!(view.read_with(cx, |this, _| this.setup.hosts == [SAVED]));
    tap(&view, cx, "settings-erase");
    tap(&view, cx, "settings-erase-confirm");
    until(&view, cx, "the erase", |this| !this.setup.busy);
    assert_eq!(key.erases.load(Ordering::SeqCst), 1);
    let _ = std::fs::remove_dir_all(&store.root);
}

#[gpui::test]
fn issue_269_cancel_changes_nothing_and_erase_forgets(cx: &mut TestAppContext) {
    let store = store("cancel");
    let root = store.root.clone();
    // A trusted host key and a Herdr 2 layout of the host.
    let pin = "sandbox ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHooS6ZFNGKNoEEPg0yvrG/ZYGJxNIk98w7H1XHhFMkt\n";
    std::fs::write(root.join("ssh/known_hosts"), pin).unwrap_or_else(|e| panic!("{e}"));
    let hex: String = SAVED.bytes().map(|b| format!("{b:02x}")).collect();
    let layout = root.join(format!("herdr2/core-{hex}-default.json"));
    std::fs::create_dir_all(root.join("herdr2")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&layout, "{}").unwrap_or_else(|e| panic!("{e}"));
    let before = files(&root);
    assert!(before.len() >= 3, "{before:?}");
    let (view, cx, key, _held) = page(cx, &store, &[HOST, SAVED]);

    let here = |cx: &mut VisualTestContext| {
        let still = view.read_with(cx, |this, _| {
            this.terminal.live.connected && this.setup.hosts == [HOST, SAVED]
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
    cx.update(|window, cx| view.update(cx, |this, cx| reopen(this, window, cx)));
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
        let lines = result(this);
        assert!(lines.iter().any(|line| line.contains(SAVED)), "{lines:?}");
    });
    let _ = std::fs::remove_dir_all(root);
}

//! #269: an erase takes every saved host with its records, then the key,
//! and says what stays.
use super::*;
use crate::{
    et::{
        self,
        destination::{HostEt, Limit},
    },
    hosts::ssh_options::SshOptions,
};
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

const HOSTS: [&str; 2] = ["a@mac", "b@mini"];
/// Each host answers with a key of its own.
const KEYS: [&str; 2] = [
    "AAAAC3NzaC1lZDI1NTE5AAAAIHooS6ZFNGKNoEEPg0yvrG/ZYGJxNIk98w7H1XHhFMkt",
    "AAAAC3NzaC1lZDI1NTE5AAAAIHooS6ZFNGKNoEEPg0yvrG/ZYGJxNIk98w7H1XHhFMku",
];

struct Recording {
    erases: AtomicUsize,
    result: Result<(), Failure>,
}

impl Recording {
    fn new(result: Result<(), Failure>) -> Self {
        Self {
            erases: AtomicUsize::new(0),
            result,
        }
    }
}

impl Provider for Recording {
    fn supported(&self) -> bool {
        true
    }
    fn read_or_initialize(&self) -> Result<String, Failure> {
        panic!("an erase reads no key")
    }
    fn replace(&self) -> Result<String, Failure> {
        panic!("an erase replaces no key")
    }
    fn erase(&self) -> Result<(), Failure> {
        self.erases.fetch_add(1, Ordering::SeqCst);
        self.result
    }
}

fn must<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|e| panic!("{e}"))
}

/// Two saved hosts with pins, and a Herdr 2 layout of the first.
fn fixture(name: &str) -> (Store, PathBuf, PathBuf) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/erase-tests/{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    let layouts = root.join("herdr2");
    must(fs::create_dir_all(root.join("ssh")));
    must(fs::create_dir_all(&layouts));
    let store = Store { root: root.clone() };
    let mut pins = String::new();
    for (host, key) in HOSTS.into_iter().zip(KEYS) {
        must(store.save_with_name(host, None));
        let (_, machine) = host.split_once('@').unwrap_or_default();
        pins.push_str(&format!("{machine} ssh-ed25519 {key}\n"));
    }
    must(fs::write(root.join("ssh/known_hosts"), pins));
    let hex: String = HOSTS[0].bytes().map(|b| format!("{b:02x}")).collect();
    let layout = layouts.join(format!("core-{hex}-default.json"));
    for host in HOSTS {
        let et = HostEt::new(None, Limit::Any).unwrap_or_else(|e| panic!("{e:?}"));
        must(et::settings::change(&root, host, Some(et)));
    }
    must(fs::write(&layout, "{}"));
    must(crate::core::running_only::set(&root, HOSTS[1], true));
    // A new key on this iPad: both hosts wait for its line.
    for key in KEYS {
        crate::settings::key_memory::waiting_hosts(&root, &format!("ssh-ed25519 {key} ipad"));
    }
    (store, layouts, layout)
}

/// The files below `root` that name a host or remember the key.
fn naming(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in must(fs::read_dir(root)) {
        let path = must(entry).path();
        if path.is_dir() {
            found.extend(naming(&path));
            continue;
        }
        let text = String::from_utf8_lossy(&must(fs::read(&path))).into_owned();
        let named = HOSTS
            .iter()
            .filter_map(|host| host.split_once('@'))
            .any(|(_, machine)| text.contains(machine));
        if named || text.contains("fingerprint") {
            found.push(path);
        }
    }
    found
}

#[test]
fn issue_269_an_erase_leaves_no_host_pin_layout_or_key() {
    let (store, layouts, layout) = fixture("all");
    assert_eq!(naming(&store.root).len(), 5, "a weak fixture");
    let provider = Recording::new(Ok(()));
    let (saved, report) = must(erase(&store, Some(&layouts), &provider));
    assert_eq!(provider.erases.load(Ordering::SeqCst), 1);
    assert_eq!(saved.targets, [""; 0]);
    assert_eq!(must(store.load_hosts()).targets, [""; 0]);
    let pins = must(fs::read_to_string(store.root.join("ssh/known_hosts")));
    assert_eq!(pins.trim(), "", "a pin is left");
    assert!(!layout.exists());
    assert_eq!(naming(&store.root), Vec::<PathBuf>::new());
    for host in HOSTS {
        assert_eq!(et::settings::host_in(&store.root, host), None, "{host}");
    }
    assert_eq!(report.kept, []);
    assert_eq!(report.key, Ok(()));
    let text = report.lines().join("\n");
    for host in HOSTS {
        assert!(text.contains(host), "{text}");
    }
    assert!(text.contains("authorized_keys") && text.contains("key is erased"));
}

#[test]
fn issue_269_a_key_that_stays_is_named_and_the_hosts_still_go() {
    let (store, layouts, _) = fixture("key-stays");
    let provider = Recording::new(Err(Failure::Locked));
    let (saved, report) = must(erase(&store, Some(&layouts), &provider));
    assert_eq!(saved.targets, [""; 0]);
    let text = report.lines().join("\n");
    assert!(text.contains("key is still here (Locked)"), "{text}");
    assert!(!text.contains("key is erased"), "{text}");
}

/// A jump cannot go before the host that is reached through it.
#[test]
fn issue_269_a_jump_goes_after_the_host_behind_it() {
    let (store, layouts, _) = fixture("jump");
    let through = SshOptions {
        jumps: vec![HOSTS[0].into()],
        ..Default::default()
    };
    must(store.save_host(HOSTS[1], None, Some(&through), None));
    assert!(store.delete(HOSTS[0], None).is_err(), "the jump is in use");
    let (saved, report) = must(erase(&store, Some(&layouts), &Recording::new(Ok(()))));
    assert_eq!(saved.targets, [""; 0], "{:?}", report.kept);
    assert_eq!(report.erased.len(), 2);
}

/// A host that cannot be forgotten is still listed, and the key goes.
#[test]
fn issue_269_a_host_that_stays_is_named() {
    let (store, layouts, layout) = fixture("host-stays");
    // A directory where the layout file is: it cannot be removed as a file.
    must(fs::remove_file(&layout));
    must(fs::create_dir_all(layout.join("in-the-way")));
    let provider = Recording::new(Ok(()));
    let (saved, report) = must(erase(&store, Some(&layouts), &provider));
    assert_eq!(saved.targets, [HOSTS[0]]);
    assert_eq!(report.erased, [HOSTS[1]]);
    assert_eq!(provider.erases.load(Ordering::SeqCst), 1);
    let text = report.lines().join("\n");
    assert!(text.contains("a@mac is still saved"), "{text}");
}

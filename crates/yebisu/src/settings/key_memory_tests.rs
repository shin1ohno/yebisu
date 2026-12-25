use super::*;

const A: &str = "restrict ecdsa-sha2-nistp256 AAAA yebisu-iPad";
const RENAMED: &str = "restrict ecdsa-sha2-nistp256 AAAA yebisu-Travel";
const B: &str = "restrict ecdsa-sha2-nistp256 BBBB yebisu-iPad";

pub(crate) struct Container(pub(crate) PathBuf);
impl Container {
    pub(crate) fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("yebisu-key-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
        Self(root)
    }

    pub(crate) fn hosts(&self, targets: &[&str]) {
        let selected = targets.first().copied().unwrap_or_default();
        let body = json!({"version": 1, "targets": targets, "selected": selected, "names": {}});
        fs::write(self.0.join("yebisu-hosts.json"), body.to_string())
            .unwrap_or_else(|error| panic!("{error}"));
    }
}
impl Drop for Container {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn review_8954263055_each_host_waits_until_it_accepts_the_new_key() {
    let container = Container::new("waits");
    let root = &container.0;
    container.hosts(&["me@one", "me@two"]);
    assert!(waiting_hosts(root, A).is_empty(), "the first key ever seen");
    assert!(
        waiting_hosts(root, RENAMED).is_empty(),
        "the iPad's name is no key"
    );

    assert_eq!(waiting_hosts(root, B), ["me@one", "me@two"]);
    assert_eq!(waiting_hosts(root, B), ["me@one", "me@two"], "a relaunch");
    signed_in(root, "me@one");
    assert_eq!(waiting_hosts(root, B), ["me@two"]);
    container.hosts(&["me@one", "me@three"]);
    assert!(
        waiting_hosts(root, B).is_empty(),
        "a deleted host needs nothing"
    );

    let stored = fs::read_to_string(root.join(FILE)).unwrap_or_default();
    assert!(!stored.contains("BBBB"), "{stored}");
}

#[test]
fn an_unreadable_record_says_nothing_and_blocks_nothing() {
    let container = Container::new("unreadable");
    container.hosts(&["me@one"]);
    for body in ["", "[]", r#"{"fingerprint":1,"waiting":[]}"#] {
        let _ = fs::write(container.0.join(FILE), body);
        signed_in(&container.0, "me@one");
        assert!(waiting_hosts(&container.0, B).is_empty(), "{body}");
        assert_eq!(waiting_hosts(&container.0, A), ["me@one"], "{body}");
    }
}

#[test]
fn the_notice_names_three_hosts_and_counts_the_rest() {
    let hosts = |count: usize| (1..=count).map(|n| format!("me@h{n}")).collect::<Vec<_>>();
    assert_eq!(notice(&[]), None);
    assert!(notice(&hosts(2)).is_some_and(|text| text.ends_with("on me@h1, me@h2.")));
    assert!(notice(&hosts(5)).is_some_and(|text| text.ends_with("me@h3 and 2 more.")));
}

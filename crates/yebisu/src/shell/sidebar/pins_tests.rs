use super::*;
use std::fs;

const FILE: &str = "yebisu-agent-pins.json";

#[test]
fn agent_pin_survives_restart_and_drops_closed_panes() -> Result<()> {
    let root = std::env::var_os("TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("yebisu-sidebar-pins-{}", std::process::id()));
    let id = AgentIdentity {
        host: "test".into(),
        kind: HerdrKind::Herdr1,
        pane: "w1:p1".into(),
    };
    let mut snapshot: ClientShellSnapshot = serde_json::from_str(crate::mock_peer::SNAPSHOT)
        .unwrap_or_else(|e| panic!("snapshot: {e}"));
    let Some(pane) = snapshot.panes.first_mut() else {
        panic!("fixture has no pane");
    };
    pane.pane_id.clone_from(&id.pane);
    let boot = snapshot.boot_id.clone();
    let mut pins = Pins::default();
    pins.toggle(id.clone(), boot.clone());
    pins.save(&root, Shelf::Pins)?;
    let mut loaded = Pins::load(&root, Shelf::Pins)?;
    assert_eq!(loaded.index(&id, &boot), Some(0));
    loaded.reconcile(&id.host, &snapshot);
    assert_eq!(loaded.index(&id, &boot), Some(0));
    snapshot.panes.clear();
    loaded.reconcile(&id.host, &snapshot);
    loaded.save(&root, Shelf::Pins)?;
    assert_eq!(Pins::load(&root, Shelf::Pins)?.index(&id, &boot), None);
    fs::remove_dir_all(root)?;
    Ok(())
}

fn state_root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("yebisu-pins-{name}-{}", std::process::id()))
}

fn numbered(pane: usize) -> AgentIdentity {
    AgentIdentity {
        host: "test".into(),
        kind: HerdrKind::Herdr1,
        pane: format!("w1:p{pane}"),
    }
}

fn pinned(count: usize) -> Pins {
    let mut pins = Pins::default();
    for pane in 0..count {
        pins.toggle(numbered(pane), "boot".into());
    }
    pins
}

/// herdr-app #39: a shorter list saved over a longer one leaves no tail of
/// it, and a file that does not parse is refused and kept as it is.
#[test]
fn issue_39_a_short_save_leaves_no_tail_and_a_bad_file_is_kept() -> Result<()> {
    let root = state_root("tail");
    let file = root.join(FILE);
    pinned(20).save(&root, Shelf::Pins)?;
    let long = fs::read(&file)?;
    pinned(1).save(&root, Shelf::Pins)?;
    let one = pinned(1);
    assert_eq!(
        Pins::load(&root, Shelf::Pins)?.newest_first,
        one.newest_first
    );
    let short = fs::read(&file)?;
    assert!(serde_json::from_slice::<Value>(&short).is_ok(), "a tail");
    assert!(short.len() < long.len());
    // What the report found on disk: the new list, then the old one's end.
    let mut mixed = short;
    mixed.extend_from_slice(&long[long.len() - 600..]);
    fs::write(&file, &mixed)?;
    assert!(
        Pins::load(&root, Shelf::Pins).is_err(),
        "a mixed file was read as pins"
    );
    assert_eq!(fs::read(&file)?, mixed);
    fs::remove_dir_all(root)?;
    Ok(())
}

/// herdr-app #39: a burst of changes never writes the file twice at once.
/// One save runs; what changed meanwhile is saved after it, as one list.
#[gpui::test(iterations = 20)]
fn issue_39_quick_changes_are_saved_one_at_a_time_and_end_with_the_last(
    cx: &mut gpui::TestAppContext,
) {
    let root = state_root("quick");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        this.shell.sidebar.pin_store = Store::Ready {
            root: root.clone(),
            saved: 0,
            writing: false,
        };
        // Pins 0 to 19 go on, then 3 to 19 off again.
        for pane in (0..20).chain(3..20) {
            let pins = &this.shell.sidebar.pins;
            pins.borrow_mut().toggle(numbered(pane), "boot".into());
            this.flush_sidebar_pins(cx);
        }
    });
    let mut written = Vec::new();
    while cx.executor().tick() {
        if root.join(FILE).exists() {
            let pins = Pins::load(&root, Shelf::Pins).unwrap_or_else(|e| panic!("load: {e}"));
            written.push(pins.newest_first);
        }
    }
    written.dedup();
    let want = [pinned(1).newest_first, pinned(3).newest_first];
    assert_eq!(written, want);
    let _ = fs::remove_dir_all(root);
}

/// herdr-app #39: pins changed after a file that does not parse was read do
/// not replace it: what it holds can still be saved by hand.
#[gpui::test]
fn issue_39_pins_changed_after_a_bad_read_do_not_replace_the_file(cx: &mut gpui::TestAppContext) {
    let root = state_root("bad");
    let file = root.join(FILE);
    let bad = b"[{\"host\":\"a\"}]tail";
    fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.run_until_parked();
    // The control: after a good read the same change is saved.
    for (bytes, kept) in [(&b"[]"[..], false), (&bad[..], true)] {
        fs::write(&file, bytes).unwrap_or_else(|e| panic!("{e}"));
        view.update(cx, |this, cx| {
            this.sidebar_marks_loaded(Shelf::Pins, root.clone(), Pins::load(&root, Shelf::Pins));
            let pins = &this.shell.sidebar.pins;
            pins.borrow_mut().toggle(numbered(1), "boot".into());
            this.flush_sidebar_pins(cx);
        });
        cx.run_until_parked();
        let now = fs::read(&file).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(now == bytes, kept, "{}", String::from_utf8_lossy(&now));
    }
    let _ = fs::remove_dir_all(root);
}

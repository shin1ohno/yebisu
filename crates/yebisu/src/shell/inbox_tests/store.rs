//! The read marks' file.
use super::super::store::{Store, load, save};
use super::*;
use yebisu_parity::inbox::ReadMarks;

fn directory(name: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-inbox-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    root
}

/// An agent read here stays read after a restart, while the daemon still
/// says Done for the same change; its next finish is news again.
#[gpui::test]
fn a_read_agent_stays_read_after_a_restart(cx: &mut TestAppContext) {
    let root = directory("restart");
    let (view, cx) = window(cx, 1200.);
    view.update(cx, |this, _| this.shell.inbox.store = Store::open(&root));
    says(
        &view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 4)],
    );
    view.update(cx, |this, cx| {
        let key = super::super::feed::daemon_key("a", "w1:p1");
        let effects = this.shell.inbox.model.mark_read(&key);
        this.run_inbox_effects(effects, cx);
    });
    cx.run_until_parked();
    let marks = load(&root).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(marks.iter().count(), 1);

    let (again, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    again.update(cx, |this, _| {
        this.shell.inbox.store = Store::open(&root);
        this.shell.inbox.model.restore(marks);
    });
    says(
        &again,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 4)],
    );
    assert_eq!(rows(&again, cx), ["Idle: One"]);
    says(
        &again,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 6)],
    );
    assert_eq!(rows(&again, cx), ["Done: One*"]);
    let _ = std::fs::remove_dir_all(root);
}

/// A damaged file starts again; a newer build's file is refused, so it is
/// never written over.
#[test]
fn a_damaged_file_starts_again_and_a_newer_one_is_left_alone() {
    let root = directory("damaged");
    let file = root.join("yebisu-inbox-read.json");
    let write = |text: &str| std::fs::write(&file, text).unwrap_or_else(|e| panic!("{e}"));
    write("{");
    assert_eq!(load(&root).ok(), Some(ReadMarks::default()));
    write(r#"{"version":2,"marks":[]}"#);
    assert!(load(&root).is_err());
    save(&root, &ReadMarks::default()).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(load(&root).ok(), Some(ReadMarks::default()));
    let _ = std::fs::remove_dir_all(root);
}

/// A deleted host leaves no read mark behind (#250).
#[gpui::test]
fn a_deleted_host_leaves_no_mark(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    says(
        &view,
        cx,
        "a",
        &[agent("w1:p1", "One", AgentStatus::Done, 4)],
    );
    says(
        &view,
        cx,
        "ab",
        &[agent("w1:p1", "Two", AgentStatus::Done, 4)],
    );
    view.update(cx, |this, cx| {
        for host in ["a", "ab"] {
            let key = super::super::feed::daemon_key(host, "w1:p1");
            this.shell.inbox.model.mark_read(&key);
        }
        this.board.hidden.remove("a");
        this.forget_sidebar_host("a", cx);
        let left = this.shell.inbox.model.marks().iter();
        let left = left.map(|mark| mark.key.host.clone()).collect::<Vec<_>>();
        assert_eq!(left, ["ab"]);
    });
}

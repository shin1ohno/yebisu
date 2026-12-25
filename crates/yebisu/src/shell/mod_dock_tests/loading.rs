//! #2093: the marker of a mod's first load in a running window.
use super::*;
use crate::mod_view::load_guard::LoadGuard;

fn marks(root: &std::path::Path) -> usize {
    std::fs::read_dir(root).map_or(0, Iterator::count)
}

#[gpui::test]
fn issue_2093_a_skipped_mod_says_so_and_comes_back_when_asked(cx: &mut TestAppContext) {
    let name = format!("yebisu-mod-dock-loading-{}", std::process::id());
    let root = std::env::temp_dir().join(name);
    std::fs::remove_dir_all(&root).ok();
    let counter = Fixture::Counter
        .publish(1)
        .unwrap_or_else(|e| panic!("{e}"));
    // An earlier launch ended while it drew the counter.
    LoadGuard::new(root.clone(), "fixture")
        .in_launch("earlier")
        .begin(&counter, false)
        .unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = terminal(cx);
    view.update(cx, |this, cx| {
        this.shell.mod_panels.loading.root = Some(root.clone());
        this.load_mod_fixture("counter".into(), cx);
        this.load_mod("clock".into(), || Fixture::Status.publish(1), false, cx);
    });
    cx.run_until_parked();
    redraw(&view, cx);
    let entries = view.read_with(cx, |this, _| this.mod_entries());
    let states: Vec<_> = entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry.skipped, entry.reason.is_some()))
        .collect();
    assert_eq!(states, [("clock", false, false), ("fixture", true, true)]);
    assert_eq!(marks(&root), 1, "the marker of a mod without fault stayed");
    panels::tap(cx, "shell-status-mods");
    panels::tap(cx, "shell-mods-retry-1");
    redraw(&view, cx);
    let error = view.read_with(cx, |this, _| {
        let entries = this.mod_entries();
        entries.iter().find_map(|entry| entry.reason.clone())
    });
    assert_eq!(error, None);
    assert_eq!(marks(&root), 0);
    std::fs::remove_dir_all(&root).ok();
}

#[gpui::test]
fn a_mod_that_is_refused_before_it_is_read_leaves_no_marker(cx: &mut TestAppContext) {
    let name = format!("yebisu-mod-dock-refused-{}", std::process::id());
    let root = std::env::temp_dir().join(name);
    std::fs::remove_dir_all(&root).ok();
    let (view, cx) = terminal(cx);
    view.update(cx, |this, cx| {
        this.shell.mod_panels.loading.root = Some(root.clone());
        // No copy of a mod can have this name.
        let id = "x".repeat(300_000);
        this.load_mod(id, || Fixture::Status.publish(1), false, cx);
    });
    cx.run_until_parked();
    let refused = view.read_with(cx, |this, _| this.shell.mod_view.error.is_some());
    assert!(refused);
    assert_eq!(marks(&root), 0, "the next launch would skip it as a crash");
    std::fs::remove_dir_all(&root).ok();
}

#[gpui::test]
fn a_mod_without_a_marker_comes_back_when_asked(cx: &mut TestAppContext) {
    let name = format!("yebisu-mod-dock-full-{}", std::process::id());
    let root = std::env::temp_dir().join(name);
    // No marker can be written, as on a full disk.
    std::fs::write(&root, b"").unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = terminal(cx);
    view.update(cx, |this, cx| {
        this.shell.mod_panels.loading.root = Some(root.clone());
        this.load_mod_fixture("counter".into(), cx);
    });
    cx.run_until_parked();
    redraw(&view, cx);
    assert!(cx.debug_bounds("mod-node-3").is_none());
    panels::tap(cx, "shell-status-mods");
    panels::tap(cx, "shell-mods-retry-0");
    redraw(&view, cx);
    assert!(cx.debug_bounds("mod-node-3").is_some());
    std::fs::remove_file(&root).ok();
}

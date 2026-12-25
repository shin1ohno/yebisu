use super::*;
use crate::shell::{entry_move::LegacyBands, entry_points};

/// Hosts and Settings share the footer. New space belongs in the header.
#[test]
fn sidebar_footer_has_new_space_hosts_settings() {
    for kind in [HerdrKind::Herdr1, HerdrKind::Herdr2] {
        let items: Vec<_> = footer_items(kind).iter().map(|e| e.item).collect();
        assert_eq!(items, [FooterItem::Hosts, FooterItem::Settings], "{kind:?}");
        let state = ChromeState {
            kind,
            connected: true,
            ..ChromeState::default()
        };
        let points = footer_entry_points(&state);
        assert!(points.iter().any(|point| {
            point.action == EntryAction::NewSpace
                && point.place == Place::SidebarHeader
                && point.enabled
                && point.reason.is_none()
        }));
        assert!(!points.iter().any(|point| {
            point.action == EntryAction::NewSpace && point.place == Place::SidebarFooter
        }));
        // The frame model sees them, and New space is now required (A4).
        let all = entry_points::chrome_entry_points(&state, LegacyBands::current());
        assert!(
            entry_points::required_entry_actions(&state).contains(&EntryAction::NewSpace),
            "{kind:?}"
        );
        for action in [EntryAction::Hosts, EntryAction::Settings] {
            assert!(
                all.iter()
                    .any(|p| p.action == action && p.place == Place::SidebarFooter && p.enabled),
                "{kind:?}: {action:?}"
            );
        }
    }
    // A hidden sidebar draws no footer, so it offers no place.
    let hidden = ChromeState {
        sidebar_hidden: true,
        ..ChromeState::default()
    };
    assert!(footer_entry_points(&hidden).is_empty());
    assert_eq!(FooterItem::NewSpace.label(), "New space");
    assert_eq!(FooterItem::Hosts.label(), "Hosts");
    assert_eq!(FooterItem::Settings.label(), "Settings");
    assert_eq!(FOOTER_ROW_HEIGHT, 44.0);
}

#[gpui::test]
fn sidebar_footer_height_matches_the_rendered_footer(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let footer = cx
        .debug_bounds("shell-sidebar-footer")
        .unwrap_or_else(|| panic!("sidebar footer not painted"));
    assert_eq!(footer.size.height, px(crate::layout::SIDEBAR_FOOTER_HEIGHT));
}

/// Opens Settings, Sidebar on a settings folder that holds `stored`.
fn with_settings<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    stored: Option<&str>,
) -> (std::path::PathBuf, Entity<Smoke>, &'a mut VisualTestContext) {
    let root = std::env::temp_dir().join(format!("yebisu-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    if let Some(order) = stored {
        let document = serde_json::json!({
            "version": 1, "language": "en-US", "compact": false,
            "terminal_priority": false, "board_hidden": false, "nav_order": order,
        });
        std::fs::write(root.join("yebisu-settings.json"), document.to_string())
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let (view, cx) = start_app(cx, &root);
    (root, view, cx)
}

/// An app started on the settings folder `root`.
fn start_app<'a>(
    cx: &'a mut TestAppContext,
    root: &std::path::Path,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let host = crate::settings::SettingsHost::open(root.to_path_buf());
    let host = host.unwrap_or_else(|e| panic!("{e}"));
    let (view, cx, _wire) = connected(cx);
    view.update(cx, |this, _| this.settings = Some(host));
    settle(&view, cx);
    (view, cx)
}

/// Waits until the settings are loaded and every change is on disk.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        cx.notify();
        this.settings.as_ref().is_some_and(|host| host.ready())
    }) {
        assert!(Instant::now() < deadline, "settings timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

fn place(cx: &mut VisualTestContext, id: &'static str) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is not drawn"))
}

/// Whether Settings is drawn before Hosts, in the sidebar and in the rail.
/// Neither button may be missing from either.
fn settings_first(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (bool, bool) {
    let hosts = place(cx, "shell-footer-hosts");
    let settings = place(cx, "shell-footer-settings");
    let sidebar = settings.origin.x < hosts.origin.x;
    view.update(cx, |this, cx| {
        this.toggle_sidebar();
        cx.notify();
    });
    cx.run_until_parked();
    let rail = place(cx, "rail-settings").origin.y < place(cx, "rail-hosts").origin.y;
    view.update(cx, |this, cx| {
        this.toggle_sidebar();
        cx.notify();
    });
    cx.run_until_parked();
    (sidebar, rail)
}

#[gpui::test]
fn issue_1179_settings_can_stand_before_hosts(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    let (root, view, cx) = with_settings(cx, "issue-1179", None);
    assert_eq!(settings_first(&view, cx), (false, false));
    let gear = place(cx, "shell-footer-settings").center();
    cx.simulate_click(gear, Modifiers::none());
    cx.run_until_parked();
    for id in [
        "settings-page-sidebar",
        "settings-nav-order-1",
        "settings-close",
    ] {
        let at = place(cx, id).center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }
    settle(&view, cx);
    assert_eq!(settings_first(&view, cx), (true, true));
    // A moved button still does its own work.
    let gear = place(cx, "shell-footer-settings").center();
    cx.simulate_click(gear, Modifiers::none());
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.settings_modal));
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn issue_1179_a_tapped_order_is_in_the_file_and_in_the_next_app(cx: &mut TestAppContext) {
    let (root, view, cx) = with_settings(cx, "issue-1179-tap", None);
    for id in [
        "shell-footer-settings",
        "settings-page-sidebar",
        "settings-nav-order-1",
        "settings-close",
    ] {
        let at = place(cx, id).center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    }
    settle(&view, cx);
    view.update(cx, |this, _| this.settings = None);
    let stored = std::fs::read(root.join("yebisu-settings.json"));
    let stored = stored.unwrap_or_else(|e| panic!("{e}"));
    let stored: serde_json::Value =
        serde_json::from_slice(&stored).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(stored["nav_order"], "settings-first");
    let (next, cx) = start_app(cx, &root);
    assert_eq!(settings_first(&next, cx), (true, true));
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn issue_1179_the_order_is_kept_after_a_restart(cx: &mut TestAppContext) {
    let (root, view, cx) = with_settings(cx, "issue-1179-saved", Some("settings-first"));
    assert_eq!(settings_first(&view, cx), (true, true));
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn issue_1179_an_unknown_order_keeps_both_buttons(cx: &mut TestAppContext) {
    let (root, view, cx) = with_settings(cx, "issue-1179-bogus", Some("bogus"));
    assert_eq!(settings_first(&view, cx), (false, false));
    let _ = std::fs::remove_dir_all(root);
}

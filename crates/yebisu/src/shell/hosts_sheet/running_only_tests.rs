use super::*;
use gpui::{Modifiers, TestAppContext, size};

const HOST: &str = "dev@running-only.home.local";

#[gpui::test]
fn issue_2076_one_tap_in_edit_host_turns_the_choice_on_and_off(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-only-sheet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.shell.hosts_sheet.auto_opened = true;
        this.shell.hosts_sheet.et.root = Some(root.clone());
        this.hosts_open_add(SheetMode::Add, "", cx);
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("host-running-only").is_none(),
        "Add host is unchanged"
    );
    view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Edit, HOST, cx)
    });
    cx.run_until_parked();
    for on in [true, false] {
        assert_eq!(running_only::is_on(&root, HOST), !on);
        let toggle = cx
            .debug_bounds("host-running-only")
            .unwrap_or_else(|| panic!("the row"));
        cx.simulate_click(toggle.center(), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(running_only::is_on(&root, HOST), on);
    }
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn issue_2076_a_damaged_list_is_said_and_one_tap_turns_this_host_off(cx: &mut TestAppContext) {
    const OTHER: &str = "dev@other.home.local";
    let root = std::env::temp_dir().join(format!("yebisu-only-damaged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let hosts = serde_json::json!(
        {"version": 1, "targets": [HOST, OTHER], "selected": HOST, "names": {}});
    let made = std::fs::create_dir_all(&root)
        .and_then(|()| std::fs::write(root.join("yebisu-hosts.json"), hosts.to_string()))
        .and_then(|()| std::fs::write(root.join("yebisu-running-only.json"), "{"));
    assert!(made.is_ok(), "{made:?}");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into(), OTHER.into()];
        this.shell.hosts_sheet.auto_opened = true;
        this.shell.hosts_sheet.et.root = Some(root.clone());
        this.hosts_open_add(SheetMode::Edit, HOST, cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-running-only-damaged").is_some());
    let toggle = cx
        .debug_bounds("host-running-only")
        .unwrap_or_else(|| panic!("the row"));
    cx.simulate_click(toggle.center(), Modifiers::default());
    cx.run_until_parked();
    assert!(!running_only::is_on(&root, HOST));
    assert!(running_only::is_on(&root, OTHER));
    assert!(cx.debug_bounds("host-running-only-damaged").is_none());
    let _ = std::fs::remove_dir_all(root);
}

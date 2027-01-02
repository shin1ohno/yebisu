//! Settings › Sidebar › Measure, pressed as its owner does. Against hosts:
//! `ux_lab::measured`.
use super::wave_one_tests::{bounds, open_sheet, press};
use crate::{
    app::Smoke,
    measure::{
        here, is_on,
        reading::{directory, lines},
    },
    settings::SettingsHost,
};
use gpui::{TestAppContext, VisualTestContext};
use std::time::Duration;

fn sheet<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
) -> (
    gpui::Entity<Smoke>,
    &'a mut VisualTestContext,
    std::path::PathBuf,
) {
    let root = directory(name);
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    here().write_to(root.join("measure"));
    let host = SettingsHost::open(root.join("settings")).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = open_sheet(cx, Some(host));
    press(cx, "settings-page-sidebar");
    (view, cx, root.join("measure"))
}

fn settled() {
    std::thread::sleep(Duration::from_millis(100));
}

#[gpui::test]
fn on_again_begins_another_file_and_delete_takes_them_all(cx: &mut TestAppContext) {
    let (view, cx, root) = sheet(cx, "measure-sheet");
    let screen = bounds(cx, "settings-screen-new");
    let on = bounds(cx, "settings-measure-on");
    assert_eq!(on.right(), screen.right(), "the same segments");
    assert!(on.top() >= screen.bottom(), "below the screen");
    assert!(!is_on());

    for round in 1..=3 {
        press(cx, "settings-measure-on");
        assert!(is_on(), "{round}");
        // A touch makes the file; the press itself came before it.
        press(cx, "settings-page-sidebar");
        settled();
        assert_eq!(here().counted(), Some(round));
    }
    press(cx, "settings-measure-off");
    assert!(!is_on());
    let begins = |root: &std::path::Path| -> Vec<serde_json::Value> {
        let mut lines = lines(root);
        lines.retain(|line| line["e"] == "begin");
        lines.iter().map(|line| line["pressed"].clone()).collect()
    };
    assert_eq!(begins(&root), [true; 3], "each is a round of the owner's");
    view.read_with(cx, |this, _| assert!(!this.settings_values().measure));

    press(cx, "settings-measure-on");
    press(cx, "settings-measure-delete");
    settled();
    // The tap is the first line of the fourth.
    assert_eq!(here().counted(), Some(4), "one tap deletes nothing");
    press(cx, "settings-measure-delete");
    settled();
    assert_eq!(here().counted(), Some(0));
    assert!(is_on(), "whoever measures goes on, in a file of its own");
    press(cx, "settings-page-sidebar");
    settled();
    assert_eq!(here().counted(), Some(1));
    press(cx, "settings-measure-off");
    assert_eq!(begins(&root), [false], "and no new round");
}

#[gpui::test]
fn a_disk_that_refuses_turns_it_off(cx: &mut TestAppContext) {
    let (view, cx, root) = sheet(cx, "measure-sheet-refused");
    std::fs::write(&root, "a file where the folder should be").unwrap_or_else(|e| panic!("{e}"));
    press(cx, "settings-measure-on");
    press(cx, "settings-page-sidebar");
    settled();
    view.update(cx, |this, cx| {
        this.poll_measure(cx);
        assert!(!this.settings_values().measure);
    });
    assert!(!is_on() && here().has_failed());
}

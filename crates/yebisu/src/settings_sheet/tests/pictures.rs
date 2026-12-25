//! Settings › Display, Pictures in Herdr 2 terminals.
use super::wave_one_tests::{document, open_sheet, press, store, wait_for_save};
use crate::{app::Smoke, settings::SettingsHost};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

fn on(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| {
        let switch = this.shell.single_pane.pictures().on();
        assert_eq!(this.settings_values().pictures, switch);
        // What a worker of this view reads.
        let worker = this.shell.single_pane.mailbox().for_connection(None);
        assert_eq!(worker.pictures.on(), switch);
        switch
    })
}

#[gpui::test]
fn f39_pictures_are_on_until_they_are_switched_off_and_that_is_kept(cx: &mut TestAppContext) {
    let root = store("pictures");
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx) = open_sheet(cx, Some(host));
    wait_for_save(&view, cx);
    assert!(on(&view, cx), "the default");
    press(cx, "settings-page-fonts");
    // The last row of the page.
    view.update(cx, |this, cx| {
        let page = this.shell.indicators.settings_content.handle();
        page.set_offset(point(px(0.), -page.max_offset().y));
        cx.notify();
    });
    cx.run_until_parked();
    press(cx, "settings-pictures-0");
    assert!(!on(&view, cx));
    wait_for_save(&view, cx);
    assert_eq!(document(&root)["herdr2_pictures"], "off");
    view.update(cx, |this, _| this.select_host("other"));
    assert!(!on(&view, cx), "another host");

    // A new start of the app: On until the file is read.
    let again = SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |this, _| {
        this.settings = Some(again);
        this.shell.single_pane.pictures().set(true);
    });
    wait_for_save(&view, cx);
    assert!(!on(&view, cx), "after a restart");
    press(cx, "settings-pictures-1");
    assert!(on(&view, cx));
    wait_for_save(&view, cx);
    assert_eq!(document(&root).get("herdr2_pictures"), None);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn f39_a_damaged_choice_of_pictures_is_on() {
    let field = &crate::settings::pictures::PICTURES;
    for stored in [
        serde_json::json!({}),
        serde_json::json!({"herdr2_pictures": "on"}),
        serde_json::json!({"herdr2_pictures": "OFF"}),
        serde_json::json!({"herdr2_pictures": ""}),
        serde_json::json!({"herdr2_pictures": false}),
        serde_json::json!({"herdr2_pictures": null}),
        serde_json::json!({"herdr2_pictures": ["off"]}),
    ] {
        assert!(field.read(&stored), "{stored}");
    }
    assert!(!field.read(&serde_json::json!({"herdr2_pictures": "off"})));
}

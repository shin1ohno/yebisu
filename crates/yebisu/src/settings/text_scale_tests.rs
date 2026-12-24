#![cfg(any())] // PORTING: not adapted to the input port yet
//! The app zoom in the settings file: 100% is not written, a size survives a
//! restart, and a bad value loads 100% without touching the other settings.
use crate::{
    app::Smoke,
    settings::{
        SettingsHost, store,
        tests::{directory, wait},
    },
    text_scale::{Step, TextScale},
};
use gpui::{AppContext as _, Context, Entity, TestAppContext};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const KEY: &str = "text_scale_percent";

fn stored(root: &Path) -> Value {
    let bytes = fs::read(root.join("yebisu-settings.json"))
        .unwrap_or_else(|e| panic!("read settings: {e}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("parse settings: {e}"))
}

/// A settings file with another choice the zoom must leave alone.
fn write(root: &Path, zoom: Option<Value>) {
    let mut document = json!({"version":1,"language":"en-US","compact":true,
        "terminal_priority":false,"board_hidden":false,"copy_on_select":true});
    if let Some(zoom) = zoom {
        document[KEY] = zoom;
    }
    fs::create_dir_all(root).unwrap_or_else(|e| panic!("create {root:?}: {e}"));
    fs::write(root.join("yebisu-settings.json"), document.to_string())
        .unwrap_or_else(|e| panic!("write settings: {e}"));
}

fn percent(value: u64) -> TextScale {
    TextScale::from_percent(value).unwrap_or_else(|| panic!("{value}% is not offered"))
}

fn launch(root: &Path, cx: &mut TestAppContext) -> Entity<Smoke> {
    let host = SettingsHost::open(root.to_path_buf()).unwrap_or_else(|e| panic!("open: {e}"));
    let view = cx.new(Smoke::new);
    view.update(cx, |this, _| this.settings = Some(host));
    view
}

fn settle(this: &mut Smoke, cx: &mut Context<Smoke>) {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        this.poll_settings(cx);
        if this.settings.as_ref().is_some_and(SettingsHost::ready) {
            break;
        }
        assert!(Instant::now() < until, "settings did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(this.settings_error.is_none(), "{:?}", this.settings_error);
}

#[test]
fn a_missing_unknown_or_invalid_zoom_loads_100_and_keeps_the_rest() {
    for (name, zoom, expected) in [
        ("missing", None, 100),
        ("saved", Some(json!(150)), 150),
        ("between-steps", Some(json!(130)), 100),
        ("smallest", Some(json!(80)), 80),
        ("too-small", Some(json!(70)), 100),
        ("too-large", Some(json!(1_000_000)), 100),
        ("negative", Some(json!(-125)), 100),
        ("fraction", Some(json!(1.25)), 100),
        ("text", Some(json!("125")), 100),
        ("null", Some(Value::Null), 100),
        ("list", Some(json!([125])), 100),
    ] {
        let root = directory(&format!("zoom-{name}"));
        write(&root, zoom);
        let loaded = store::load(&root).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(loaded.text_scale, percent(expected), "{name}");
        assert!(loaded.compact && loaded.copy_on_select, "{name}");
    }
}

#[gpui::test]
fn a_zoom_survives_a_restart_and_100_is_not_written(cx: &mut TestAppContext) {
    let root = directory("zoom-restart");
    write(&root, None);
    launch(&root, cx).update(cx, |this, cx| {
        settle(this, cx);
        this.text_scale.allow_every_step();
        this.step_text_scale(Step::Larger, cx);
        this.step_text_scale(Step::Larger, cx);
        // The polls that follow push the live values; the size must stay.
        settle(this, cx);
        assert_eq!(this.text_scale.chosen, percent(125));
    });
    assert_eq!(stored(&root)[KEY], 125);
    assert_eq!(stored(&root)["copy_on_select"], true);

    launch(&root, cx).update(cx, |this, cx| {
        settle(this, cx);
        assert_eq!(this.text_scale.chosen, percent(125));
        this.step_text_scale(Step::Reset, cx);
        settle(this, cx);
    });
    assert_eq!(stored(&root).get(KEY), None);
    assert_eq!(stored(&root)["copy_on_select"], true);
}

#[gpui::test]
fn a_key_pressed_before_the_file_loads_wins(cx: &mut TestAppContext) {
    // Command-0 chooses the size already shown, so only the press itself says
    // that the file's 150% is no longer wanted.
    for (step, expected) in [(Step::Reset, 100), (Step::Larger, 110)] {
        let root = directory(&format!("zoom-before-load-{expected}"));
        write(&root, Some(json!(150)));
        launch(&root, cx).update(cx, |this, cx| {
            this.text_scale.allow_every_step();
            this.step_text_scale(step, cx);
            settle(this, cx);
            assert_eq!(this.text_scale.chosen, percent(expected), "{step:?}");
            assert!(this.terminal.compact, "the file's other choices load");
        });
        let saved = stored(&root).get(KEY).and_then(Value::as_u64);
        assert_eq!(saved, (expected != 100).then_some(expected), "{step:?}");
    }
}

#[test]
fn another_setting_edited_before_the_file_loads_keeps_its_zoom() {
    let root = directory("zoom-other-edit");
    write(&root, Some(json!(175)));
    let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("open: {e}"));
    let mut values = host.draft.clone();
    values.board_hidden = true;
    host.edit(values);
    wait(&mut host, SettingsHost::ready);
    assert_eq!(host.draft.text_scale, percent(175));
    assert_eq!(stored(&root)[KEY], 175);
}

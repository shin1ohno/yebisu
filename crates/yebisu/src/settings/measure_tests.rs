//! Settings › Sidebar's Measure is off until its owner turns it on, is stored
//! as the screen beside it is, and a launch that finds it on measures.
use super::*;
use crate::{
    measure::reading::directory,
    settings::{
        SettingsHost, Values, store,
        tests::{directory as settings, wait},
    },
};
use std::path::Path;

const KEY: &str = MEASURE.key;

fn stored(root: &Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(root.join("yebisu-settings.json"));
    let bytes = bytes.unwrap_or_else(|e| panic!("read settings: {e}"));
    let stored = serde_json::from_slice::<serde_json::Value>(&bytes);
    stored
        .unwrap_or_else(|e| panic!("parse settings: {e}"))
        .get(KEY)
        .cloned()
}

#[test]
fn measure_is_off_and_off_is_not_written() {
    assert!(!Values::default().measure);
    let root = settings("measure-default");
    store::save(&root, &Values::default()).unwrap_or_else(|e| panic!("save: {e}"));
    assert_eq!(stored(&root), None);
    let loaded = store::load(&root).unwrap_or_else(|e| panic!("load: {e}"));
    assert!(!loaded.measure);
    for (word, on) in [("on", true), ("off", false), ("always", false)] {
        let mut values = Values::default();
        let document = serde_json::json!({ KEY: word });
        (MEASURE.set)(&mut values, MEASURE.read(&document));
        assert_eq!(values.measure, on, "{word}");
    }
}

#[test]
fn measure_chosen_before_load_wins_over_the_file() {
    let root = settings("measure-early");
    let on = Values {
        measure: true,
        ..Values::default()
    };
    store::save(&root, &on).unwrap_or_else(|e| panic!("save: {e}"));
    assert_eq!(stored(&root), Some("on".into()));
    let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("open: {e}"));
    host.edit_measure(Values::default());
    wait(&mut host, SettingsHost::ready);
    assert!(!host.draft.measure);
    assert_eq!(stored(&root), None);
}

#[gpui::test]
fn a_launch_that_finds_it_on_measures(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext as _;
    let (root, files) = (settings("measure-launch"), directory("measure-launch"));
    let on = Values {
        measure: true,
        ..Values::default()
    };
    store::save(&root, &on).unwrap_or_else(|e| panic!("save: {e}"));
    crate::measure::here().write_to(files.clone());
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("open: {e}"));
    let view = cx.new(crate::app::Smoke::new);
    view.update(cx, |this, cx| {
        this.settings = Some(host);
        assert!(!crate::measure::is_on(), "until the file was read");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !this.settings.as_ref().is_some_and(SettingsHost::ready) {
            this.poll_settings(cx);
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // The next polls push the live values; the choice must stay.
        this.poll_settings(cx);
        assert!(crate::measure::is_on() && this.settings_values().measure);
        // Something to write down.
        this.measure_phase(gpui::AppLifecyclePhase::Inactive);
        this.choose_measure(false, cx);
        assert!(!crate::measure::is_on());
    });
    let lines = crate::measure::reading::lines(&files);
    let begin = lines.first().unwrap_or_else(|| panic!("no file"));
    assert_eq!(begin["pressed"], false, "the round before goes on");
}

//! Settings › Sidebar's screen is stored as the density is: the one as before
//! is the default and is not written, the new one survives a restart, and a
//! file without the key or with a name this build does not know loads the one
//! as before.
use super::*;
use crate::{
    settings::{
        SettingsHost, Values, store,
        tests::{directory, wait},
    },
    shell::design::{Design, current},
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const KEY: &str = SCREEN_DESIGN.key;

fn stored(root: &Path) -> serde_json::Value {
    let bytes = fs::read(root.join("yebisu-settings.json"))
        .unwrap_or_else(|e| panic!("read settings: {e}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("parse settings: {e}"))
}

/// A settings file as `store::load` wants it, with `screen` under its key.
fn write(root: &Path, screen: Option<serde_json::Value>) {
    let mut document = serde_json::json!({"version":1,"language":"en-US","compact":false,
        "terminal_priority":false,"board_hidden":false});
    if let Some(screen) = screen {
        document[KEY] = screen;
    }
    fs::create_dir_all(root).unwrap_or_else(|e| panic!("create {root:?}: {e}"));
    fs::write(root.join("yebisu-settings.json"), document.to_string())
        .unwrap_or_else(|e| panic!("write settings: {e}"));
}

fn open(root: &Path) -> SettingsHost {
    SettingsHost::open(root.to_path_buf()).unwrap_or_else(|e| panic!("open: {e}"))
}

fn open_loaded(root: &Path) -> SettingsHost {
    let mut host = open(root);
    wait(&mut host, SettingsHost::ready);
    host
}

fn with(values: &Values, screen: ScreenDesign) -> Values {
    Values {
        screen_design: screen,
        ..values.clone()
    }
}

#[test]
fn screen_design_defaults_to_as_before_and_is_not_written() {
    assert_eq!(Values::default().screen_design, ScreenDesign::AsBefore);
    let root = directory("screen-default");
    store::save(&root, &Values::default()).unwrap_or_else(|e| panic!("save: {e}"));
    assert_eq!(stored(&root).get(KEY), None);
    let loaded = store::load(&root).unwrap_or_else(|e| panic!("load: {e}"));
    assert_eq!(loaded.screen_design, ScreenDesign::AsBefore);
}

#[test]
fn screen_design_new_survives_a_restart() {
    let root = directory("screen-new");
    let mut host = open_loaded(&root);
    host.edit(with(&host.draft, ScreenDesign::New));
    wait(&mut host, SettingsHost::ready);
    drop(host);
    assert_eq!(stored(&root)["screen_design"], "new");
    let mut restarted = open_loaded(&root);
    assert_eq!(restarted.error, None);
    assert_eq!(restarted.draft.screen_design, ScreenDesign::New);
    // Back to the screen as before removes the key, as every default does.
    restarted.edit(with(&restarted.draft, ScreenDesign::AsBefore));
    wait(&mut restarted, SettingsHost::ready);
    assert_eq!(stored(&root).get(KEY), None);
}

#[test]
fn screen_design_missing_or_unknown_loads_as_before() {
    for (name, screen, expected) in [
        ("screen-old", None, ScreenDesign::AsBefore),
        (
            "screen-unknown",
            Some("newest".into()),
            ScreenDesign::AsBefore,
        ),
        ("screen-type", Some(1.into()), ScreenDesign::AsBefore),
        (
            "screen-named",
            Some("as-before".into()),
            ScreenDesign::AsBefore,
        ),
        ("screen-new-file", Some("new".into()), ScreenDesign::New),
    ] {
        let root = directory(name);
        write(&root, screen);
        let loaded = store::load(&root).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(loaded.screen_design, expected, "{name}");
    }
}

#[test]
fn screen_design_chosen_before_load_wins_over_the_file() {
    for (name, file, chosen) in [
        ("screen-early-new", "as-before", ScreenDesign::New),
        ("screen-early-before", "new", ScreenDesign::AsBefore),
    ] {
        let root = directory(name);
        write(&root, Some(file.into()));
        let mut host = open(&root);
        host.edit_screen_design(with(&host.draft, chosen));
        wait(&mut host, SettingsHost::ready);
        assert_eq!(host.draft.screen_design, chosen, "{name}");
        let written = (chosen == ScreenDesign::New).then(|| "new".into());
        assert_eq!(stored(&root).get(KEY).cloned(), written, "{name}");
    }
}

fn smoke(root: &Path, cx: &mut gpui::TestAppContext) -> gpui::Entity<crate::app::Smoke> {
    use gpui::AppContext as _;
    let host = open(root);
    let view = cx.new(crate::app::Smoke::new);
    view.update(cx, |this, _| this.settings = Some(host));
    view
}

fn settle(this: &mut crate::app::Smoke, cx: &mut gpui::Context<crate::app::Smoke>) {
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

#[gpui::test]
fn screen_design_draws_the_design_and_survives_the_poll(cx: &mut gpui::TestAppContext) {
    let root = directory("screen-smoke");
    let choose = |this: &mut crate::app::Smoke, screen, cx: &mut gpui::Context<_>| {
        this.apply_settings(with(&this.settings_values(), screen), cx);
        assert_eq!(this.settings_values().screen_design, screen);
        // The next polls push the live values; the choice must stay.
        settle(this, cx);
        assert_eq!(this.settings_values().screen_design, screen);
    };
    smoke(&root, cx).update(cx, |this, cx| {
        settle(this, cx);
        assert_eq!(current(), Design::default());
        choose(this, ScreenDesign::New, cx);
        assert_eq!(current(), Design::new_screen());
        choose(this, ScreenDesign::AsBefore, cx);
        assert_eq!(current(), Design::default());
    });
    write(&root, Some("new".into()));
    smoke(&root, cx).update(cx, |this, cx| {
        assert_eq!(current(), Design::default(), "until the file was read");
        settle(this, cx);
        assert_eq!(current(), Design::new_screen());
        // This thread may run other tests.
        choose(this, ScreenDesign::AsBefore, cx);
    });
}

use super::*;
use crate::device_check::{
    bench_tests::{Bench, scratch, turn},
    tap::Tape,
};
use gpui::TestAppContext;
use std::time::{Duration, Instant};
use yebisu_check::catalog::{Act, Program};

fn good(found: &Finding) {
    assert!(found.is_good(), "{found:?}");
}
fn bad(found: &Finding, says: &str) {
    assert!(
        matches!(found, Finding::Bad(why) if why.contains(says)),
        "{found:?}"
    );
}
pub(super) fn write(path: &Path, text: &str) {
    let parent = path.parent().unwrap_or_else(|| panic!("no parent"));
    std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(path, text).unwrap_or_else(|error| panic!("{error}"));
}
pub(super) fn why<T: std::fmt::Debug>(result: Result<T>) -> String {
    match result {
        Ok(value) => panic!("passed: {value:?}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_build_names_a_clean_commit() {
    let clean = "0123456789abcdef0123456789abcdef01234567";
    good(&commit(Some(clean)));
    bad(&commit(None), "does not know");
    bad(&commit(Some(&format!("{clean}-dirty"))), "-dirty");
    bad(&commit(Some("main")), "main");
}

#[test]
fn a_device_is_a_real_one_with_a_model_and_a_version() {
    let build = |environment, model: &str, os: &str| Build {
        commit: String::new(),
        version: String::new(),
        sdk: String::new(),
        fork: String::new(),
        model: model.into(),
        os: os.into(),
        environment,
    };
    good(&device(&build(Environment::Device, "iPad16,6", "26.1")));
    bad(
        &device(&build(Environment::Simulator, "iPad16,6", "26.1")),
        "iPad",
    );
    bad(&device(&build(Environment::Device, "", "26.1")), "26.1");
    bad(&device(&build(Environment::Device, "iPad16,6", "")), "iPad");
}

#[test]
fn the_bundle_is_the_one_app_with_all_its_files() {
    good(&bundle_id(Some("com.shin1ohno.yebisu")));
    bad(&bundle_id(Some("com.example.other")), "other");
    bad(&bundle_id(None), "none");
    let bundle = scratch("auto-bundle");
    for file in BUNDLED {
        write(&bundle.join(file), "");
    }
    good(&bundle_files(&bundle));
    let _ = std::fs::remove_file(bundle.join(BUNDLED[0]));
    bad(&bundle_files(&bundle), "Bold.ttf");
    let _ = std::fs::remove_dir_all(bundle);
}

#[test]
fn settings_survive_the_file_in_every_field() {
    let root = scratch("auto-settings");
    assert!(round_trip(&root).is_ok());
    let left = std::fs::read_dir(&root).into_iter().flatten().count();
    assert_eq!(left, 0, "nothing stays behind");
    // A field left at its default would hide that the file forgot it.
    let (changed, default) = (changed(), Values::default());
    for field in crate::settings::input_options::FIELDS {
        assert_ne!(
            (field.get)(&changed),
            (field.get)(&default),
            "{}",
            field.key
        );
    }
    crate::settings::save_copy(&root, &changed).unwrap_or_else(|error| panic!("{error}"));
    assert!(settings_file(&root, &changed, true).is_ok());
    assert!(why(settings_file(&root, &changed, false)).contains("not saved"));
    assert!(why(settings_file(&root, &default, true)).contains("differ"));
    let is = |option, value| option_is(&root, &changed, option, value);
    for (option, value) in [
        ("theme", "high-contrast"),
        ("option_key", "alt"),
        ("compact", "true"),
        ("terminal_font_size", "17.0"),
        ("text_scale_percent", "125"),
    ] {
        assert!(is(option, value).is_ok(), "{option}");
        assert!(is(option, "other").is_err(), "{option}");
        // In force, but the file has the default.
        let file = root.join("other");
        crate::settings::save_copy(&file, &default).unwrap_or_else(|error| panic!("{error}"));
        assert!(why(option_is(&file, &changed, option, value)).contains("in the file"));
    }
    write(&root.join("yebisu-settings.json"), "{");
    assert!(settings_file(&root, &changed, true).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_practice_host_in_the_saved_hosts_is_found() {
    let root = scratch("auto-hosts");
    let practice = super::super::practice::address("h1");
    let listed =
        |hosts: &[&str]| -> Vec<String> { hosts.iter().map(|host| (*host).to_owned()).collect() };
    let save = |hosts: &[&str]| {
        let text = serde_json::json!({"version": 1, "targets": hosts, "selected": hosts[0],
            "names": {}});
        write(&root.join("yebisu-hosts.json"), &text.to_string());
    };
    assert!(hosts_file(&root, &[]).is_ok(), "no file, no host");
    save(&["me@first", "me@second"]);
    let shown = listed(&["me@first", "me@second", &practice]);
    assert!(hosts_file(&root, &shown).is_ok());
    let lost = why(hosts_file(&root, &listed(&["me@first"])));
    assert!(
        lost.contains("2 saved, 1 listed"),
        "counts, no names: {lost}"
    );
    save(&["me@first", &practice]);
    assert!(why(hosts_file(&root, &shown)).contains("practice host"));
    // A file the store refuses, with a reason that names a saved host.
    let text = serde_json::json!({"version": 1, "targets": ["me@first"], "selected": "me@first",
        "names": {}, "ssh_options": {"me@first": {"jumps": ["me@secret"]}}});
    write(&root.join("yebisu-hosts.json"), &text.to_string());
    let store = crate::hosts::Store { root: root.clone() };
    assert!(
        store
            .load_hosts()
            .is_err_and(|error| error.to_string().contains("me@"))
    );
    assert!(!why(hosts_file(&root, &shown)).contains("me@"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn every_open_host_follows_the_setting() {
    good(&follow(vec![true, true]));
    bad(&follow(vec![true, false]), "1 wait for a tap");
    assert!(matches!(follow(Vec::new()), Finding::Open(_)));
}

/// The gesture puts every option back first; the owner's own are no first start.
#[test]
fn a_first_start_has_the_settings_of_no_file() {
    let scratch = scratch("auto-first-start");
    std::fs::create_dir_all(&scratch).unwrap_or_else(|error| panic!("{error}"));
    assert!(fresh_settings(&scratch, &Values::default()).is_ok());
    assert!(why(fresh_settings(&scratch, &changed())).contains("other settings"));
    let root = scratch.join(format!("yebisu-first-start-{}", std::process::id()));
    crate::settings::save_copy(&root, &Values::default()).unwrap_or_else(|e| panic!("{e}"));
    assert!(why(fresh_settings(&scratch, &Values::default())).contains("has a settings file"));
    let _ = std::fs::remove_dir_all(scratch);
}

/// The checks that are true of this test's process too.
const HERE: &[&str] = &[
    // keep-sorted start
    "fonts",
    "fork_pin",
    "fresh_settings",
    "hosts_file",
    "hosts_mark",
    "log",
    "log_pid",
    "log_startup",
    "log_window",
    "settings_file",
    "settings_round_trip",
    // keep-sorted end
];

#[gpui::test]
fn every_named_check_starts_and_leaves_one_result(cx: &mut TestAppContext) {
    let _bench = Bench::new("auto-names");
    let tape = Tape::start();
    let (turn, alive) = turn();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    for name in NAMES {
        view.update(cx, |this, cx| start(this, name, &turn, cx))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
    // Some look again until their own time is over.
    let mut names: Vec<String> = Vec::new();
    let end = Instant::now() + Duration::from_secs(20);
    while names.len() < NAMES.len() && Instant::now() < end {
        cx.executor().advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
        for (_, event) in tape.take() {
            if let Event::Auto { name, ok, .. } = event {
                // No host test may stand for the device, its bundle, its key or
                // its memory.
                assert!(!ok || HERE.contains(&&*name), "{name} passed");
                names.push(name);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    names.sort();
    assert_eq!(names, NAMES);
    view.update(cx, |this, cx| {
        for name in [
            "",
            "no_such_check",
            "log_has:not_a_code",
            "log_has:",
            "option:theme",
            "option:no_such=1",
            "painted_row:",
            "kind:",
            "results_complete:no/such",
        ] {
            assert!(start(this, name, &turn, cx).is_err(), "{name}");
        }
        for name in [
            "log_has:grace_held",
            "log_lacks:panic",
            "option:theme=owner-default",
        ] {
            assert!(start(this, name, &turn, cx).is_ok(), "{name}");
        }
        // The session moves on before any of them has its result: in the next
        // attempt it would stand for a check that has not run.
        drop(alive);
    });
    cx.executor().advance_clock(log::LOG_WAIT * 2);
    std::thread::sleep(log::LOG_WAIT);
    cx.executor().advance_clock(log::LOG_WAIT * 2);
    cx.run_until_parked();
    let late = tape
        .take()
        .into_iter()
        .filter(|(_, event)| matches!(event, Event::Auto { .. }))
        .count();
    assert_eq!(late, 0, "a late result is dropped");
}

/// The page says how long the app needs. A check that looks for longer would run
/// into the next gesture, or end without an answer.
#[test]
fn every_check_ends_within_its_gesture() {
    let program = Program::shipped().unwrap_or_else(|error| panic!("{error}"));
    let catalog = program.everything;
    let mut late = Vec::new();
    for gesture in catalog.gestures.iter().filter(|gesture| gesture.alone) {
        let planned = Duration::from_secs(gesture.seconds.into());
        for act in &gesture.prepare {
            if let Act::Auto { name } = act
                && longest(name, planned) >= planned
            {
                late.push((&gesture.id, name));
            }
        }
    }
    assert!(late.is_empty(), "{late:#?}");
}

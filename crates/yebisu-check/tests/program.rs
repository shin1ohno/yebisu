//! The sessions: which device is offered which, what each of them asks, and that
//! none of them can settle what is about another device.
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
use yebisu_check::{
    catalog::{Device, Program},
    result::Environment,
};

fn shipped() -> Program {
    Program::shipped().unwrap_or_else(|error| panic!("{error}"))
}

/// The inventory's items by id, with their kind and platforms.
fn inventory() -> BTreeMap<String, (String, Vec<String>)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../device-check/inventory");
    let files = fs::read_dir(&folder).unwrap_or_else(|error| panic!("{folder:?}: {error}"));
    let mut found = BTreeMap::new();
    for file in files.flatten().map(|file| file.path()) {
        if file.extension().is_none_or(|ending| ending != "json") {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_else(|error| panic!("{file:?}: {error}"));
        let part: Value =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{file:?}: {error}"));
        for item in part["items"].as_array().into_iter().flatten() {
            let text = |name: &str| item[name].as_str().unwrap_or_default().to_owned();
            let platforms = item["platforms"].as_array().into_iter().flatten();
            let platforms = platforms.filter_map(|one| Some(one.as_str()?.to_owned()));
            found.insert(text("id"), (text("kind"), platforms.collect()));
        }
    }
    found
}

#[test]
fn every_session_keeps_every_rule() {
    let known = inventory();
    assert!(known.len() > 2000);
    for session in &shipped().sessions {
        let catalog = &session.catalog;
        let is_record = |item: &str| known.get(item).is_some_and(|(kind, _)| kind == "record");
        let result = catalog.records_only_records(is_record);
        assert!(result.is_ok(), "{}: {result:?}", catalog.id);
        for item in catalog.items() {
            assert!(known.contains_key(item), "{item} is not in the inventory");
        }
    }
}

/// A Mac without a hand must not pass what the iPad has to show, nor the other way.
#[test]
fn a_session_asks_only_what_is_about_its_device() {
    let known = inventory();
    let program = shipped();
    for session in &program.sessions {
        let platform = match session.device {
            Device::Mac => "mac",
            Device::Ipad | Device::IpadMini => "ipad",
        };
        for item in session.catalog.items() {
            let (_, platforms) = &known[item];
            assert!(
                platforms.iter().any(|one| one == platform),
                "{}: {item} is about {platforms:?}",
                session.catalog.id
            );
        }
    }
    // An item of both is asked on both.
    let asked = |device: Device| -> BTreeSet<&str> {
        let sessions = program.sessions.iter().filter(|one| one.device == device);
        sessions.flat_map(|one| one.catalog.items()).collect()
    };
    let (ipad, mac) = (asked(Device::Ipad), asked(Device::Mac));
    assert!(
        ipad.len() > 150 && mac.len() > 10,
        "{} {}",
        ipad.len(),
        mac.len()
    );
    for item in ipad.union(&mac) {
        let (_, platforms) = &known[*item];
        if platforms.len() == 2 {
            assert!(ipad.contains(item) && mac.contains(item), "{item}");
        }
    }
}

/// A stage's file that nobody compiled in would be missing on the iPad only.
#[test]
fn every_file_of_the_catalog_is_shipped() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("catalog");
    let files = fs::read_dir(&folder).unwrap_or_else(|error| panic!("{folder:?}: {error}"));
    let names: BTreeSet<String> = files
        .flatten()
        .filter_map(|file| Some(file.path().file_stem()?.to_str()?.to_owned()))
        .filter(|name| name != "index")
        .collect();
    let program = shipped();
    let stages = program.sessions.iter().flat_map(|one| &one.catalog.stages);
    let stages: BTreeSet<String> = stages.map(|stage| stage.id.clone()).collect();
    assert_eq!(names, stages);
}

#[test]
fn a_device_is_known_by_its_model_or_its_screen() {
    use Environment::{Device as Real, HostTest, Mac, Simulator};
    for (environment, model, side, device) in [
        (Real, "iPad17,4", Some(1032.0), Device::Ipad),
        (Real, "iPad13,18", Some(820.0), Device::Ipad),
        (Real, "iPad16,2", None, Device::IpadMini),
        // One that is newer than this list.
        (Real, "iPad99,1", Some(744.0), Device::IpadMini),
        (Real, "iPad99,1", None, Device::Ipad),
        (Simulator, "iPad16,1", Some(744.0), Device::IpadMini),
        (Mac, "Mac16,10", Some(744.0), Device::Mac),
        (HostTest, "", Some(600.0), Device::Ipad),
    ] {
        let found = Device::of(environment, model, side);
        assert_eq!(found, device, "{environment:?} {model} {side:?}");
    }
}

fn stage(id: &str, gestures: &[(&str, Value)]) -> String {
    let gestures: Vec<Value> = gestures
        .iter()
        .map(|(name, devices)| {
            json!({"id": name, "title": name, "steps": ["."], "seconds": 5, "claims": [
                {"items": [format!("i/{name}")], "say": "x", "source": "hand", "for": devices,
                    "checks": [{"check": "receives", "stream": "x"}]}]})
        })
        .collect();
    json!({"stage": {"id": id, "title": id, "setup": []}, "gestures": gestures}).to_string()
}

fn index(sessions: &[(&str, &str, Value)]) -> String {
    let sessions: Vec<Value> = sessions
        .iter()
        .map(|(id, device, stages)| json!({"id": id, "title": id, "for": device, "stages": stages}))
        .collect();
    json!({"sessions": sessions}).to_string()
}

#[test]
fn a_session_has_its_own_stages_and_claims() {
    let a = stage("a", &[("a.1", json!([])), ("a.2", json!(["mac"]))]);
    let b = stage("b", &[("b.1", json!(["ipad", "mac"]))]);
    let c = stage("c", &[("c.1", json!(["ipad_mini"]))]);
    let files = [("a", a.as_str()), ("b", &b), ("c", &c)];
    let index = index(&[
        ("hour", "ipad", json!(["b", "a", "c"])),
        ("mac", "mac", json!(["a", "b"])),
        ("mini", "ipad_mini", json!(["c", "a"])),
        ("visit", "ipad", json!([])),
    ]);
    let program = Program::assemble(&index, &files).unwrap_or_else(|error| panic!("{error}"));
    let order = |id: &str| -> (Vec<String>, Vec<String>) {
        let Some(session) = program.session(id) else {
            panic!("no {id}")
        };
        let catalog = &session.catalog;
        (
            catalog.stages.iter().map(|one| one.id.clone()).collect(),
            catalog.gestures.iter().map(|one| one.id.clone()).collect(),
        )
    };
    let named = |ids: &[&str]| -> Vec<String> { ids.iter().map(|id| (*id).to_owned()).collect() };
    // A stage with nothing for the device is none of the session's.
    assert_eq!(order("hour"), (named(&["b", "a"]), named(&["b.1", "a.1"])));
    assert_eq!(order("mac"), (named(&["a", "b"]), named(&["a.2", "b.1"])));
    assert_eq!(order("mini"), (named(&["c", "a"]), named(&["c.1", "a.1"])));
    // One without a gesture is not offered yet.
    let offered = |device| -> Vec<&str> {
        let sessions = program.offered(device);
        sessions.map(|one| one.catalog.id.as_str()).collect()
    };
    assert_eq!(offered(Device::Ipad), ["hour"]);
    assert_eq!(offered(Device::IpadMini), ["mini"]);
    assert_eq!(offered(Device::Mac), ["mac"]);
    // What only another session asks for is known, so nobody waits for it here.
    let hour = program.session("hour").map(|one| &one.catalog.elsewhere);
    let elsewhere: Vec<&String> = hour.into_iter().flatten().collect();
    assert_eq!(elsewhere, ["i/a.2", "i/c.1"]);
}

#[test]
fn an_index_that_does_not_fit_is_refused() {
    let one = |id: &str, name: &str| stage(id, &[(name, json!([]))]);
    let (a, b) = (one("a", "a.1"), one("b", "b.1"));
    let strange = a.replace("\"id\":\"a.1\"", "\"id\":\"a.1\",\"stage\":\"b\"");
    let files = [("a", a.as_str()), ("b", b.as_str())];
    type Row<'a> = (&'a str, String, [(&'a str, &'a str); 2]);
    let hour = |stages: Value| index(&[("hour", "ipad", stages)]);
    let refused: Vec<Row<'_>> = vec![
        ("no file for stage z", hour(json!(["a", "b", "z"])), files),
        ("leaves out stage b", hour(json!(["a"])), files),
        ("appears twice", hour(json!(["a", "b", "a"])), files),
        (
            "is about a",
            hour(json!(["a", "b"])),
            [("a", &a), ("b", &a)],
        ),
        (
            "names b",
            hour(json!(["a", "b"])),
            [("a", &strange), ("b", &b)],
        ),
        (
            "session hour appears twice",
            index(&[
                ("hour", "ipad", json!(["a", "b"])),
                ("hour", "mac", json!(["a"])),
            ]),
            files,
        ),
    ];
    for (why, index, files) in refused {
        match Program::assemble(&index, &files) {
            Ok(_) => panic!("{index} was accepted"),
            Err(error) => assert!(error.to_string().contains(why), "{index}: {error}"),
        }
    }
}

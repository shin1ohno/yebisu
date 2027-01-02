//! YT-4: the hosts file with SSH options (C1.4). The pre-M1 file loads with
//! no options, the routes file round-trips, the frozen pre-M1 decoder still
//! reads the new file, the decode is strict, and empty options are not
//! written.
use super::{
    SavedHosts, parse,
    pin_support::{Root, options},
    ssh_options::SshOptions,
    valid_name,
};
use crate::{Error, Result};
use std::{collections::BTreeMap, fs};

const ROUTES: &[u8] = include_bytes!("fixtures/hosts-v1-routes.json");
const ORIGIN_MAIN: &[u8] = include_bytes!("fixtures/hosts-v1-origin-main.json");

fn json(bytes: &[u8]) -> Result<serde_json::Value> {
    serde_json::from_slice(bytes).map_err(|e| Error::Ssh(e.to_string()))
}

#[test]
fn the_pre_m1_file_loads_with_no_options() -> Result<()> {
    let root = Root::new("yt4-origin")?;
    fs::write(root.0.join("yebisu-hosts.json"), ORIGIN_MAIN)?;
    let hosts = root.store().load_hosts()?;
    assert_eq!(hosts.targets.len(), 2);
    assert!(hosts.ssh_options.is_empty());
    assert_eq!(
        hosts.options_of("alex@studio.home.local"),
        SshOptions::default()
    );
    Ok(())
}

#[test]
fn the_routes_file_round_trips() -> Result<()> {
    let root = Root::new("yt4-routes")?;
    let path = root.0.join("yebisu-hosts.json");
    fs::write(&path, ROUTES)?;
    let hosts = root.store().load_hosts()?;
    assert_eq!(
        hosts.options_of("alex@box.home.local"),
        options(&["sh1@pro-dev.home.local"], None)?
    );
    assert_eq!(
        hosts.options_of("sh1@100.126.36.47"),
        options(&[], Some("work-pro.home.local"))?
    );
    // A save that changes nothing writes the same document back.
    root.store()
        .save_host("alex@box.home.local", None, None, None)?;
    assert_eq!(json(&fs::read(&path)?)?, json(ROUTES)?);
    assert_eq!(root.store().load_hosts()?, hosts);
    Ok(())
}

/// `hosts.rs:181-225` at c3124af, the decoder of every build before M1.
fn frozen_decode(bytes: &[u8]) -> Result<SavedHosts> {
    let invalid = |message: &str| -> Error {
        std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_owned()).into()
    };
    if bytes.len() > 65536 {
        return Err(invalid("saved hosts too large"));
    }
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| invalid(&e.to_string()))?;
    if value["version"] != 1 {
        return Err(invalid("unsupported saved hosts version"));
    }
    let targets = value["targets"]
        .as_array()
        .ok_or_else(|| invalid("missing hosts"))?;
    if targets.len() > 32 {
        return Err(invalid("too many hosts"));
    }
    let mut result = SavedHosts::default();
    for target in targets {
        let target = target.as_str().ok_or_else(|| invalid("invalid host"))?;
        parse(target)?;
        if result.targets.iter().any(|t| t == target) {
            return Err(invalid("duplicate host"));
        }
        result.targets.push(target.to_owned());
    }
    result.selected = value["selected"]
        .as_str()
        .ok_or_else(|| invalid("missing selection"))?
        .to_owned();
    if !result.targets.contains(&result.selected)
        && !(result.targets.is_empty() && result.selected.is_empty())
    {
        return Err(invalid("selection is not saved"));
    }
    if let Some(names) = value["names"].as_object() {
        for target in &result.targets {
            if let Some(name) = names.get(target).and_then(serde_json::Value::as_str)
                && valid_name(name)
            {
                result.names.insert(target.clone(), name.to_owned());
            }
        }
    }
    Ok(result)
}

#[test]
fn a_pre_m1_build_reads_the_new_file_and_ignores_the_options() -> Result<()> {
    let old = frozen_decode(ROUTES)?;
    assert_eq!(
        old.targets,
        [
            "sh1@pro-dev.home.local",
            "alex@box.home.local",
            "sh1@100.126.36.47"
        ]
    );
    assert_eq!(old.selected, "alex@box.home.local");
    assert_eq!(
        old.names,
        BTreeMap::from([("sh1@pro-dev.home.local".to_owned(), "pro-dev".to_owned())])
    );
    assert!(old.ssh_options.is_empty());
    Ok(())
}

#[test]
fn every_invalid_entry_refuses_the_whole_file() -> Result<()> {
    let root = Root::new("yt4-strict")?;
    let path = root.0.join("yebisu-hosts.json");
    let file = |ssh_options: &str| {
        format!(
            r#"{{"version":1,"targets":["a@one","b@two","c@three","d@four"],"selected":"a@one","ssh_options":{ssh_options}}}"#
        )
    };
    for entry in [
        // The key is not a saved target.
        r#"{"z@zero":{"jumps":["a@one"]}}"#,
        // Not an object.
        r#"[]"#,
        r#"null"#,
        r#"{"b@two":"-J a@one"}"#,
        // An unknown key inside an entry, beside a valid one.
        r#"{"b@two":{"jumps":["a@one"],"permitlisten":"none"}}"#,
        r#"{"b@two":{"proxy_command":"nc"}}"#,
        // Jumps: not an array, empty, too many, not strings, not saved.
        r#"{"b@two":{"jumps":"a@one"}}"#,
        r#"{"b@two":{"jumps":[]}}"#,
        r#"{"a@one":{"jumps":["b@two","c@three","d@four","b@two"]}}"#,
        r#"{"b@two":{"jumps":[1]}}"#,
        r#"{"b@two":{"jumps":["e@five"]}}"#,
        // Aliases outside the grammar.
        r#"{"b@two":{"host_key_alias":"[box]:2222"}}"#,
        r#"{"b@two":{"host_key_alias":7}}"#,
        // Invariants: a cycle, the host itself, a shared pin name.
        r#"{"a@one":{"jumps":["b@two"]},"b@two":{"jumps":["a@one"]}}"#,
        r#"{"b@two":{"jumps":["b@two"]}}"#,
        r#"{"b@two":{"jumps":["a@one"],"host_key_alias":"one"}}"#,
    ] {
        let bytes = file(entry);
        fs::write(&path, &bytes)?;
        assert!(root.store().load_hosts().is_err(), "{entry}");
        // A refused file is never overwritten by a save.
        assert!(root.store().save_host("a@one", None, None, None).is_err());
        assert_eq!(fs::read_to_string(&path)?, bytes, "{entry}");
    }
    // Positive control: the same shape with a valid entry loads.
    fs::write(&path, file(r#"{"b@two":{"jumps":["a@one"]},"c@three":{}}"#))?;
    let hosts = root.store().load_hosts()?;
    assert_eq!(hosts.options_of("b@two").jumps, ["a@one"]);
    assert!(!hosts.ssh_options.contains_key("c@three"));
    Ok(())
}

#[test]
fn empty_options_are_not_written() -> Result<()> {
    let root = Root::new("yt4-empty")?;
    let path = root.0.join("yebisu-hosts.json");
    let store = root.store();
    store.save_host("a@one", None, None, None)?;
    store.save_host("b@two", None, Some(&options(&["a@one"], None)?), None)?;
    assert!(json(&fs::read(&path)?)?.get("ssh_options").is_some());
    // `Some(default)` clears; `None` keeps.
    store.save_host("b@two", Some("Two"), None, None)?;
    assert_eq!(store.load_hosts()?.options_of("b@two").jumps, ["a@one"]);
    store.save_host("b@two", None, Some(&SshOptions::default()), None)?;
    let written = json(&fs::read(&path)?)?;
    assert!(written.get("ssh_options").is_none(), "{written}");
    assert_eq!(written["version"], 1);
    Ok(())
}

/// Review 7397585409: a password typed into the Host field is refused, not
/// repeated in the error and not written anywhere.
#[test]
fn review_7397585409_a_typed_password_is_never_stored() -> Result<()> {
    fn files(dir: &std::path::Path, found: &mut Vec<Vec<u8>>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                files(&path, found)?;
            } else {
                found.push(fs::read(path)?);
            }
        }
        Ok(())
    }
    let root = Root::new("review-7397585409")?;
    root.store().save_host("a@one", None, None, None)?;
    let path = root.0.join("yebisu-hosts.json");
    let before = fs::read(&path)?;
    for typed in [
        "alex:s3cret@studio.home.local",
        "alex@studio.home.local:s3cret",
        "ssh://alex:s3cret@studio.home.local",
    ] {
        let Err(error) = root.store().save_host(typed, None, None, None) else {
            panic!("{typed} was saved");
        };
        assert!(!error.to_string().contains("s3cret"), "{error}");
        assert!(!format!("{error:?}").contains("s3cret"), "{error:?}");
        assert_eq!(fs::read(&path)?, before, "{typed}");
    }
    let mut found = Vec::new();
    files(&root.0, &mut found)?;
    assert!(!found.is_empty());
    for bytes in found {
        assert!(!String::from_utf8_lossy(&bytes).contains("s3cret"));
    }
    Ok(())
}

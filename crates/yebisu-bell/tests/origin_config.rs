#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `config.toml` and the identity of this host.

mod origin_support;

use origin_support::Temp;
use std::{fs, os::unix::fs::PermissionsExt as _, time::Duration};
use yebisu_bell::{
    config::{Config, Identity, Role},
    paths::StateDir,
};
use yebisu_bell_core::{framed::sha256, id::HostId, trust::Level};

fn config(state: &StateDir, text: &str) -> Result<Config, String> {
    state.write_private("config.toml", text.as_bytes()).unwrap();
    Config::load(state).map_err(|error| error.to_string())
}

#[test]
fn a_satellite_can_be_told_where_its_hub_is() {
    let temp = Temp::new();
    let hub = |line: &str| {
        let text = format!("role = \"satellite\"\n[link]\nhub = [{line}]\n");
        config(&temp.state(), &text).map(|config| (config.hub, config.typing))
    };
    let (found, typing) = hub("\"10.9.0.2:7444\", \"https://hub.local:7444\"").unwrap();
    assert_eq!(found, ["https://10.9.0.2:7444", "https://hub.local:7444"]);
    assert!(!typing);
    for wrong in [
        "\"10.9.0.2\"",
        "\"http://a:1\"",
        "\"a b:1\"",
        "7444",
        "\"a:0\"",
    ] {
        assert!(hub(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_missing_file_means_every_default() {
    let temp = Temp::new();
    let config = Config::load(&temp.state()).unwrap();
    assert_eq!(config.role, Role::Hub);
    assert_eq!(config.listen.unwrap().to_string(), "0.0.0.0:7444");
    assert_eq!(config.policy.allow, Level::Unlocked);
    assert_eq!(config.lifetime(), Duration::from_secs(24 * 60 * 60));
    assert!(!config.policy.screen_channel);
    assert!(config.policy.high_risk.is_empty());
    assert_eq!(config.policy.present_delay_seconds, 20);
    assert_eq!(config.trial, None);
    assert_eq!(config.version(), yebisu_bell::VERSION);
    let host = rustix::system::uname();
    let host = host.nodename().to_str().unwrap();
    assert!(!config.name.is_empty() && host.starts_with(&config.name));
    assert!(!config.name.contains('.'));
}

#[test]
fn the_example_of_the_documentation_loads() {
    let document = include_str!("../../../docs/bell.md");
    let start = document.find("```toml\n").unwrap() + "```toml\n".len();
    let example = &document[start..];
    let example = &example[..example.find("```").unwrap()];
    let temp = Temp::new();
    let config = config(&temp.state(), example).unwrap();
    assert_eq!(config.role, Role::Hub);
    assert_eq!(config.name, "pro-dev");
    assert!(config.version().ends_with("+trial"));
    assert_eq!(config.trial.unwrap().apns_endpoint, "http://127.0.0.1:9000");
}

#[test]
fn reads_every_key() {
    let temp = Temp::new();
    let config = config(
        &temp.state(),
        r#"
        role = "satellite"
        name = "作業機"
        [policy]
        allow = "presence"
        lifetime_minutes = 90
        screen_channel = true
        high_risk = ["terraform apply", "kubectl delete"]
        "#,
    )
    .unwrap();
    assert_eq!(config.role, Role::Satellite);
    assert_eq!(config.name, "作業機");
    assert_eq!(config.listen, None);
    assert_eq!(config.policy.allow, Level::Presence);
    assert_eq!(config.lifetime(), Duration::from_secs(90 * 60));
    assert!(config.policy.screen_channel);
    assert_eq!(config.policy.high_risk.len(), 2);
}

#[test]
fn a_mistake_is_an_error_that_names_the_key() {
    let temp = Temp::new();
    let state = temp.state();
    let long = "x".repeat(65);
    let many = format!("[policy]\nhigh_risk = [{}]", "\"x\",".repeat(65));
    for (text, named) in [
        ("rolle = \"hub\"", "rolle"),
        (
            "\n\n[policy]\nallows = \"locked\"",
            "line 4: unknown field `allows`",
        ),
        ("[trial]\napns = \"\"", "apns"),
        ("[trial]", "apns_endpoint"),
        ("role = \"relay\"", "relay"),
        ("listen = \"localhost\"", "line 1"),
        ("role = \"satellite\"\nlisten = \"0.0.0.0:7444\"", "listen"),
        ("[policy]\nallow = \"always\"", "always"),
        ("[policy]\nlifetime_minutes = 0", "lifetime_minutes"),
        ("[policy]\nlifetime_minutes = 10081", "lifetime_minutes"),
        (
            "[policy]\npresent_delay_seconds = 601",
            "present_delay_seconds",
        ),
        ("[policy]\nsubagents = \"maybe\"", "maybe"),
        ("[policy]\nturn_end = \"\"", "line 2"),
        (
            "[trial]\napns_endpoint = \"http://127.0.0.1:1\"\nlifetime_ms = 999",
            "lifetime_ms",
        ),
        ("[policy]\nhigh_risk = [\" \"]", "high_risk"),
        (many.as_str(), "high_risk"),
        ("name = \"\"", "name"),
        ("name = \"a\\nb\"", "name"),
        ("name = \"a\\u202eb\"", "name"),
        (&format!("name = \"{long}\""), "name"),
        ("name = \"a\"\nname = \"b\"", "line 2"),
    ] {
        let error = config(&state, text).unwrap_err();
        assert!(error.contains(named), "{text}: {error}");
        assert!(error.contains("config.toml"), "{error}");
    }
    fs::write(temp.path().join("config.toml"), [0xff, 0xfe]).unwrap();
    assert!(Config::load(&state).is_err());
}

#[test]
fn a_trial_never_leaves_this_machine() {
    let temp = Temp::new();
    let state = temp.state();
    let trial =
        |endpoint: &str| config(&state, &format!("[trial]\napns_endpoint = \"{endpoint}\""));
    for endpoint in [
        "http://127.0.0.1:9000",
        "http://127.0.0.1:9000/",
        "http://[::1]:9000",
    ] {
        assert!(trial(endpoint).is_ok(), "{endpoint}");
    }
    for endpoint in [
        "https://api.push.apple.com",
        "http://192.0.2.1:9000",
        "http://localhost.example.org:9000",
        "http://127.0.0.1:9000@example.org",
        "http://127.0.0.1:9000/x",
        "127.0.0.1:9000",
        "",
    ] {
        assert!(trial(endpoint).is_err(), "{endpoint}");
    }
}

#[test]
fn a_trial_may_count_lifetimes_in_milliseconds() {
    let temp = Temp::new();
    let text = "[policy]\nlifetime_minutes = 5\n[trial]\napns_endpoint = \"http://127.0.0.1:1\"";
    let minutes = config(&temp.state(), text).unwrap();
    assert_eq!(minutes.lifetime(), Duration::from_secs(300));
    let short = config(&temp.state(), &format!("{text}\nlifetime_ms = 2500")).unwrap();
    assert_eq!(short.lifetime(), Duration::from_millis(2_500));
}

#[test]
fn the_identity_stays_the_same_and_names_the_host() {
    let temp = Temp::new();
    let state = temp.state();
    assert!(Identity::load(&state).unwrap().is_none());
    let first = Identity::load_or_create(&state).unwrap();
    let again = Identity::load_or_create(&state).unwrap();
    assert_eq!(first.host(), again.host());
    let point = first.public().point();
    assert_eq!(point.len(), 65);
    assert_eq!(first.host(), HostId::from_bytes(sha256(&point)));
    first
        .public()
        .verify(b"hello", &again.sign(b"hello"))
        .unwrap();
    let file = fs::metadata(temp.path().join("identity.key")).unwrap();
    assert_eq!(file.permissions().mode() & 0o777, 0o600);

    let other = Temp::new();
    let stranger = Identity::load_or_create(&other.state()).unwrap();
    assert_ne!(stranger.host(), first.host());
}

#[test]
fn two_first_starts_agree_on_one_identity() {
    let temp = Temp::new();
    let state = temp.state();
    let hosts: Vec<HostId> = std::thread::scope(|scope| {
        let starts: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| Identity::load_or_create(&state).unwrap().host()))
            .collect();
        starts
            .into_iter()
            .map(|start| start.join().unwrap())
            .collect()
    });
    assert!(hosts.iter().all(|host| *host == hosts[0]));
}

#[test]
fn a_damaged_identity_is_never_replaced() {
    let temp = Temp::new();
    let state = temp.state();
    for damaged in [&[0; 32][..], &[1; 31], &[1; 33], b""] {
        state.write_private("identity.key", damaged).unwrap();
        let error = Identity::load_or_create(&state).unwrap_err().to_string();
        assert!(error.contains("identity.key"), "{error}");
        assert_eq!(fs::read(temp.path().join("identity.key")).unwrap(), damaged);
    }
}

#[test]
fn the_key_shows_in_no_debug_output() {
    let temp = Temp::new();
    let state = temp.state();
    state.write_private("identity.key", &[0x41; 32]).unwrap();
    let shown = format!("{:?}", Identity::load(&state).unwrap().unwrap());
    assert!(
        !shown.contains("4141") && !shown.contains("65, 65"),
        "{shown}"
    );
}

/// Only the hub sees who types, so a satellite lets it type only when asked to.
#[test]
fn a_hub_may_type_only_where_a_satellite_says_so() {
    let temp = Temp::new();
    let state = temp.state();
    let satellite = "role = \"satellite\"\n";
    assert!(!config(&state, satellite).unwrap().typing);
    let typing = |text: &str| config(&state, &format!("{satellite}[link]\n{text}"));
    assert!(typing("typing = true").unwrap().typing);
    assert!(!typing("").unwrap().typing);
    assert!(typing("type = true").is_err());
    let error = config(&state, "[link]\ntyping = true")
        .unwrap_err()
        .to_string();
    assert!(error.contains("only a satellite"), "{error}");
    let trial = "[trial]\napns_endpoint = \"http://127.0.0.1:1\"\ndial = \"127.0.0.1:2\"";
    let dial = config(&state, trial).unwrap().trial.unwrap().dial;
    assert_eq!(dial, Some("127.0.0.1:2".parse().unwrap()));
}

//! Joining, accepting devices and leaving, with the commands as the owner uses them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use http_support::Phone;
use link_support::{
    Asking, Fleet, Site, finishing, free_port, hub_config, join, link_new, paired, press,
    satellite_config, told,
};
use program_support::Running;
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};
use yebisu_bell_core::{card::Card, trust::Level};

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_joins_once_with_a_code_and_leaves_for_good() {
    let address = free_port();
    let hub = Site::started(&hub_config(address));
    let phone = paired(&hub, 1).await;
    // Nobody has written a config.toml: joining says what this host is.
    let mut mini = Site::new("");
    fs::remove_file(mini.host.state().join("config.toml")).unwrap();
    let (mut linking, code) = link_new(&hub);
    let second = hub.host.run("link new");
    assert!(stderr(&second).contains("another join code is open"));
    // The code never stands among the arguments of a program. What follows it does
    // not matter.
    let nothing = mini.host.run("join -");
    assert!(!nothing.status.success() && stderr(&nothing).contains("join code"));
    let joined = mini.host.run_with("join -", &format!(" {code} \nyes\n"));
    let text = String::from_utf8(joined.stdout.clone()).unwrap();
    assert!(
        text.contains("Joined hub") && text.contains("iPhone 1 (phone)"),
        "{text}"
    );
    assert_eq!(linking.next()["is"], "linked");
    assert!(linking.ended().1);
    let config = fs::read_to_string(mini.host.state().join("config.toml")).unwrap();
    assert_eq!(config, "role = \"satellite\"\n");

    let again = mini.host.run(&format!("join {code}"));
    assert!(!again.status.success() && stderr(&again).contains("already used"));

    mini.start();
    let fleet = Fleet {
        hub,
        address,
        satellites: vec![mini],
        ways: Vec::new(),
        phone,
    };
    fleet.connected().await;
    let mini = &fleet.satellites[0];
    let status = mini.status();
    assert_eq!(
        (&status["hub"]["state"], &status["hub"]["hub"]),
        (&json!("connected"), &json!("hub"))
    );
    assert!(mini.host.json("status").1, "all is well there");
    let links = fleet.hub.host.json("links").0;
    assert_eq!(
        (&links[0]["host"], &links[0]["connected"]),
        (&json!(mini.id()), &json!(true))
    );
    assert_eq!(fleet.hub.status()["links"], links);
    let elsewhere = mini.host.run("pair");
    assert!(stderr(&elsewhere).contains("run this command on its hub"));

    // Unlinked by its name: at once, and it may not come back.
    let name = links[0]["name"].as_str().unwrap();
    let unlinked = fleet.hub.host.command(["unlink", name]).output().unwrap();
    assert!(unlinked.status.success(), "{}", stderr(&unlinked));
    fleet
        .until("the host to be gone", |state| {
            state["hosts"].as_array().unwrap().len() == 1
        })
        .await;
    let refused = |site: &Site| {
        let why = site.status()["hub"]["why"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        why.contains("not linked")
    };
    http_support::eventually("the satellite to know", || refused(mini)).await;
    assert_eq!(fleet.hub.host.json("links").0, json!([]));

    // It forgets the hub, joins again while it runs, and is itself again.
    assert!(mini.host.run("unlink").status.success());
    assert_eq!(mini.status()["hub"]["state"], "not_joined");
    let id = mini.id();
    join(&fleet.hub, mini);
    fleet.connected().await;
    assert_eq!(fleet.satellites[0].id(), id);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_makes_no_sense_is_refused_in_words() {
    let hub = Site::started(&hub_config(free_port()));
    let (linking, code) = link_new(&hub);
    let other = Site::new("name = \"other\"\nlisten = \"127.0.0.1:0\"\n");
    let refused = other.host.run(&format!("join {code}"));
    assert!(
        stderr(&refused).contains("makes this host a hub"),
        "{}",
        stderr(&refused)
    );
    let refused = hub.host.run(&format!("join {code}"));
    assert!(stderr(&refused).contains("is a hub"));
    assert!(stderr(&hub.host.run("unlink nobody")).contains("no such linked host"));
    assert!(stderr(&hub.host.run("devices accept x")).contains("is a hub"));

    // Interrupted: the code is void at once.
    linking.signal("INT");
    linking.ended();
    let mini = Site::new(&satellite_config("mini", free_port()));
    for (code, words) in [
        (code.as_str(), "already used or is too old"),
        ("yb1.AAAA", "not a join code"),
        ("nonsense", "not a join code"),
    ] {
        let refused = mini.host.run(&format!("join {code}"));
        assert!(stderr(&refused).contains(words), "{}", stderr(&refused));
    }
    assert!(stderr(&mini.host.run("unlink")).contains("not joined"));
    // The hub's own name in other letters. The person hears it here, in words, and
    // no other place knows the word: neither a record nor a reply to a device.
    let (_linking, code) = link_new(&hub);
    let twin = Site::new("role = \"satellite\"\nname = \"HUB\"\n");
    let refused = twin.host.run_with("join -", &code);
    let complaint = stderr(&refused);
    assert!(!refused.status.success());
    assert!(
        complaint.contains("another host there has this host's name"),
        "{complaint}"
    );
    assert!(!twin.host.state().join("record").exists());
    // Another authority at the same address is another hub.
    let (token, _) = link_support::raw::open(&code);
    let address = hub.status()["addresses"][0].as_str().unwrap()[8..]
        .parse()
        .unwrap();
    let forged = link_support::raw::code(token, [9; 32], address);
    let refused = mini.host.run(&format!("join {forged}"));
    assert!(
        stderr(&refused).contains("not this hub"),
        "{}",
        stderr(&refused)
    );
}

/// The test question of a satellite takes the whole way over the hub.
#[tokio::test(flavor = "multi_thread")]
async fn a_satellite_can_test_the_whole_way() {
    let fleet = Fleet::new(&["mini"]).await;
    let mini = &fleet.satellites[0];
    let mut test = Running::of(mini.host.command(["ask-test", "--json"]).spawn().unwrap());
    let question = test.next()["question"].clone();
    let state = fleet
        .until("the test question", |state| {
            state["cards"][0]["question"] == question
        })
        .await;
    let card: Card = serde_json::from_value(state["cards"][0].clone()).unwrap();
    assert_eq!(card.host_name, "mini");
    let answer = fleet.phone.press(&card, "deny", Level::Locked, 1);
    assert_eq!(fleet.phone.answer(&answer).await["result"], "applied");
    let over: Value = test.next();
    assert_eq!(
        (&over["answered"]["choice"], &over["hub"]),
        (&json!("deny"), &json!("hub"))
    );
    assert!(test.ended().1);
    // A test question is no real one, on either host.
    fleet.gone(card.question).await;
    let (report, _) = fleet.hub.host.json("report");
    assert_eq!(report["questions"], 0, "{report}");
}

/// A device that is paired after a host has joined, and one that is revoked.
#[tokio::test(flavor = "multi_thread")]
async fn devices_come_and_go_on_a_linked_host() {
    let mut fleet = Fleet::new(&["mini"]).await;
    let state = fleet.satellites[0].host.state();
    let tablet = paired(&fleet.hub, 2).await;
    let asking = Asking::new(&state, "echo one");
    let agent = tokio::spawn(finishing(asking));
    let card = fleet.card("echo one").await;
    let phone = std::mem::replace(&mut fleet.phone, tablet);
    let answer = press(&fleet.phone, &card, "deny", 1);
    assert_eq!(told(&fleet, &answer).await, "unauthorized");
    let devices = || fleet.satellites[0].host.json("devices").0;
    let accepted = |device: &Value| (device["name"].clone(), device["accepted"].clone());
    let listed: Vec<_> = devices().as_array().unwrap().iter().map(accepted).collect();
    assert_eq!(
        listed,
        [
            (json!("iPhone 1"), json!(true)),
            (json!("iPhone 2"), json!(false))
        ]
    );
    let accept = fleet.satellites[0]
        .host
        .command(["devices", "accept", "iPhone 2"])
        .output()
        .unwrap();
    assert!(accept.status.success(), "{}", stderr(&accept));
    let answer = press(&fleet.phone, &card, "allow", 2);
    assert_eq!(told(&fleet, &answer).await, "applied");
    let taken = agent.await.unwrap();
    // The agent goes on, and the hub writes that down as well.
    taken.goes_on(&state);
    let resumed = || !fleet.hub.lines("resumed", card.question).is_empty();
    http_support::eventually("the agent to go on", resumed).await;

    let revoke = fleet
        .hub
        .host
        .command(["revoke", "iPhone 1"])
        .output()
        .unwrap();
    assert!(revoke.status.success());
    let began = Instant::now();
    http_support::eventually("the satellite to know", || {
        devices().as_array().unwrap().len() == 1
    })
    .await;
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(
        phone.client.get("/v1/state", &phone.token).await.status,
        401
    );
}

/// The owner accepts a phone whose watch was enrolled long before. The hub has
/// nothing new to say then.
#[tokio::test(flavor = "multi_thread")]
async fn the_watch_of_an_accepted_phone_counts_at_once() {
    let mut fleet = Fleet::new(&["mini"]).await;
    let state = fleet.satellites[0].host.state();
    let tablet = paired(&fleet.hub, 2).await;
    let mut watch = Phone::new(3, tablet.client.clone());
    (watch.kind, watch.hub) = ("watch", tablet.hub);
    let vouched = tablet.vouch(&watch).await;
    let enrol = tablet
        .client
        .post_as("/v1/devices/watch", &tablet.token, &vouched);
    watch.device = serde_json::from_value(enrol.await.ok()["device"].clone()).unwrap();
    watch.sign_in().await;
    let devices = || fleet.satellites[0].host.json("devices").0;
    let known = || devices().as_array().unwrap().len() == 3;
    http_support::eventually("the satellite to know of all", known).await;
    let mut accept = fleet.satellites[0]
        .host
        .command(["devices", "accept", "iPhone 2"]);
    assert!(accept.output().unwrap().status.success());
    let listed = devices();
    let mut listed = listed.as_array().unwrap().iter();
    assert!(listed.all(|device| device["accepted"] == true));

    let agent = tokio::spawn(finishing(Asking::new(&state, "echo one")));
    let card = fleet.card("echo one").await;
    fleet.phone = watch;
    let answer = press(&fleet.phone, &card, "deny", 1);
    assert_eq!(told(&fleet, &answer).await, "applied");
    agent.await.unwrap();
}

/// The hub knows a host by the name it joined with, so that is on its cards.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_keeps_the_name_it_joined_with() {
    let mut fleet = Fleet::new(&["mini"]).await;
    let site = &mut fleet.satellites[0];
    site.stop("TERM");
    let config = site.host.state().join("config.toml");
    let written = fs::read_to_string(&config).unwrap();
    fs::write(&config, written.replace("mini", "maxi")).unwrap();
    site.start();
    fleet.connected().await;
    let state = fleet.satellites[0].host.state();
    let _asking = Asking::new(&state, "echo one");
    assert_eq!(fleet.card("echo one").await.host_name, "mini");
    assert_eq!(fleet.satellites[0].status()["name"], "mini");
    // It joins again, and the program goes on under the new name.
    join(&fleet.hub, &fleet.satellites[0]);
    fleet.connected().await;
    let _asking = Asking::new(&state, "echo two");
    assert_eq!(fleet.card("echo two").await.host_name, "maxi");
}

/// The hub got another address while this host was away. The owner writes it
/// down; the membership and the accepted devices stay.
#[tokio::test(flavor = "multi_thread")]
async fn a_hub_that_moved_is_found_by_its_new_address() {
    let mut fleet = Fleet::new(&[]).await;
    let plain = "role = \"satellite\"\nname = \"mini\"\n";
    let mut site = Site::new(plain);
    join(&fleet.hub, &site);
    let state = site.host.state().to_owned();
    let membership = state.join("link.json");
    let known: Value = serde_json::from_slice(&fs::read(&membership).unwrap()).unwrap();
    let mut old = known.clone();
    (old["addresses"], old["first"]) = (json!(["https://127.0.0.1:9"]), json!([]));
    fs::write(&membership, old.to_string()).unwrap();
    site.start();
    http_support::eventually("the satellite to give up", || {
        site.status()["hub"]["why"]
            .as_str()
            .is_some_and(|why| why.contains("no address"))
    })
    .await;
    site.stop("TERM");
    let config = format!("{plain}[link]\nhub = [\"{}\"]\n", fleet.address);
    fs::write(state.join("config.toml"), config).unwrap();
    site.start();
    fleet.satellites.push(site);
    fleet.connected().await;
    let agent = tokio::spawn(finishing(Asking::new(&state, "echo one")));
    let card = fleet.card("echo one").await;
    let answer = press(&fleet.phone, &card, "allow", 1);
    assert_eq!(told(&fleet, &answer).await, "applied");
    agent.await.unwrap();
    // From now on it knows the address from the hub itself.
    fleet.satellites[0].stop("TERM");
    let now: Value = serde_json::from_slice(&fs::read(&membership).unwrap()).unwrap();
    assert_eq!(now["addresses"], known["addresses"]);
}

/// Hosts are often joined before the first phone is there. The first device is
/// taken as the owner's, once; a second one is not.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_device_of_an_empty_hub_is_accepted_and_no_other() {
    let address = free_port();
    let hub = Site::started(&hub_config(address));
    let mut mini = Site::new(&satellite_config("mini", address));
    let joined = join(&hub, &mini);
    assert_eq!(joined["devices"], json!([]));
    mini.start();
    let phone = paired(&hub, 1).await;
    let mut fleet = Fleet {
        hub,
        address,
        satellites: vec![mini],
        ways: Vec::new(),
        phone,
    };
    fleet.connected().await;
    let state = fleet.satellites[0].host.state();
    let agent = tokio::spawn(finishing(Asking::new(&state, "echo one")));
    let card = fleet.card("echo one").await;
    let answer = press(&fleet.phone, &card, "deny", 1);
    assert_eq!(told(&fleet, &answer).await, "applied");
    agent.await.unwrap();
    let paired_there = || {
        let mut lines = fleet.satellites[0].host.record();
        lines.retain(|line| line["event"] == "device_paired");
        lines
            .iter()
            .map(|line| line["device"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(paired_there(), [json!(fleet.phone.device)]);

    let tablet = paired(&fleet.hub, 2).await;
    let waiting = || fleet.satellites[0].status()["unaccepted"].clone();
    http_support::eventually("the second one", || waiting()[0]["name"] == "iPhone 2").await;
    let text = String::from_utf8(fleet.satellites[0].host.run("status").stdout).unwrap();
    assert!(text.contains("NOT ACCEPTED here"), "{text}");
    let _asking = Asking::new(&state, "echo two");
    let card = fleet.card("echo two").await;
    fleet.phone = tablet;
    let answer = press(&fleet.phone, &card, "deny", 2);
    assert_eq!(told(&fleet, &answer).await, "unauthorized");
    // A restart does not make it the first one.
    fleet.satellites[0].stop("TERM");
    fleet.satellites[0].start();
    fleet.connected().await;
    assert_eq!(
        fleet.satellites[0].status()["unaccepted"][0]["name"],
        "iPhone 2"
    );
}

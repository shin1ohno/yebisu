//! A hub that was taken over and wants a key of its own to count on a satellite.
//! It has every signature that ever passed through it, and may list what it
//! likes. The satellite is the real program; the hub is written by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use http_support::Phone;
use link_support::{
    finishing,
    lab::{Lab, SATELLITE, device, hub_id, listed},
    press,
};
use serde_json::{Value, json};
use std::time::Duration;
use yebisu_bell_core::{card::Card, id::HostId, trust::sign};

/// `phone` as the hub lists it, with what these devices signed for it.
fn endorsed(phone: &Phone, by: &[&Phone]) -> Value {
    let signed = by.iter().map(|by| (*by, by.vouches(phone)));
    with(phone, &signed.collect::<Vec<_>>())
}

fn with(phone: &Phone, signatures: &[(&Phone, String)]) -> Value {
    let mut listed = listed(phone);
    let signed =
        |(by, signature): &(&Phone, String)| json!({ "by": by.device, "signature": signature });
    listed["endorsements"] = signatures.iter().map(signed).collect();
    listed
}

/// What the satellite says to a press of each of `phones`, one after another.
struct Presses {
    card: Card,
    number: u8,
}

impl Presses {
    async fn refused(&mut self, lab: &mut Lab, phone: &Phone, what: &str) {
        self.number += 1;
        let answer = press(phone, &self.card, "allow", self.number);
        assert_eq!(lab.answer(&answer).await, "unauthorized", "{what}");
    }
}

/// The devices that the satellite says it refuses.
async fn refuses(lab: &mut Lab, wanted: &[&Phone]) {
    let wanted = json!(wanted.iter().map(|one| one.device).collect::<Vec<_>>());
    let same = |message: &Value| (message["refuses"] == wanted).then_some(());
    lab.link.hear_of(same).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_of_the_hub_never_counts() {
    let (phone, tablet) = (device(hub_id(), 1), device(hub_id(), 2));
    let evil = device(hub_id(), 9);
    let mut lab = Lab::new(SATELLITE, json!([listed(&phone)])).await;
    let mut asking = lab.ask("rm -rf /");
    let card = lab.card().await;
    let mut presses = Presses { card, number: 0 };
    let genuine = phone.vouches(&tablet);
    let entry = |other: &Phone, by, signature: &str| with(other, &[(by, signature.to_owned())]);

    let mut swapped = device(hub_id(), 9);
    swapped.device = tablet.device;
    let mut half = device(hub_id(), 2);
    half.presence = evil.presence.clone();
    let mut everyday = device(hub_id(), 1);
    everyday.presence = everyday.everyday.clone();
    let mut elsewhere = device(HostId::from_bytes([1; 32]), 1);
    elsewhere.device = phone.device;
    let mut double = device(hub_id(), 1);
    double.presence = evil.presence.clone();
    let attacks = [
        ("on its own", vec![listed(&phone), listed(&evil)]),
        (
            "vouched for by itself",
            vec![listed(&phone), endorsed(&evil, &[&evil])],
        ),
        (
            "with its own signature under the phone's name",
            vec![listed(&phone), entry(&evil, &phone, &evil.vouches(&evil))],
        ),
        (
            "with the tablet's signature",
            vec![listed(&phone), entry(&evil, &phone, &genuine)],
        ),
        (
            "with everything of the tablet but the keys",
            vec![listed(&phone), entry(&swapped, &phone, &genuine)],
        ),
        (
            "with the phone's everyday key",
            vec![
                listed(&phone),
                entry(&evil, &phone, &everyday.vouches(&evil)),
            ],
        ),
        (
            "with what the phone signed for another hub",
            vec![
                listed(&phone),
                entry(&evil, &phone, &elsewhere.vouches(&evil)),
            ],
        ),
        (
            "with both phones",
            vec![
                listed(&phone),
                listed(&double),
                entry(&evil, &phone, &evil.vouches(&evil)),
            ],
        ),
        (
            "with a phone that has the hub's presence key",
            vec![listed(&double), entry(&evil, &phone, &evil.vouches(&evil))],
        ),
    ];
    for (what, list) in attacks {
        lab.known(json!(list)).await;
        let intruder = if what.contains("everything") {
            &swapped
        } else {
            &evil
        };
        presses.refused(&mut lab, intruder, what).await;
        if what.contains("has the hub's") {
            // The phone's own keys are gone from the list, and so is its right.
            presses
                .refused(&mut lab, &phone, "the phone after that")
                .await;
        }
    }
    assert!(asking.waits());
    assert!(
        lab.site
            .host
            .record()
            .iter()
            .all(|line| line["event"] != "device_paired")
    );

    // One wrong key among right ones, for a satellite that knows the phone.
    let mut lab = Lab::new(SATELLITE, json!([listed(&phone)])).await;
    let asking = lab.ask("rm -rf /");
    presses.card = lab.card().await;
    lab.known(json!([listed(&phone), entry(&half, &phone, &genuine)]))
        .await;
    presses
        .refused(&mut lab, &half, "with one key of its own")
        .await;
    lab.known(json!([listed(&phone), entry(&tablet, &phone, &genuine)]))
        .await;
    let agent = tokio::spawn(finishing(asking));
    let denied = press(&tablet, &presses.card, "deny", 100);
    assert_eq!(lab.answer(&denied).await, "applied", "the genuine one");
    agent.await.unwrap();
}

/// Signatures have no date. Whoever was revoked must not come back with one.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_signature_brings_nobody_back() {
    let [phone, tablet, third] = [1, 2, 3].map(|seed| device(hub_id(), seed));
    let mut lab = Lab::new(SATELLITE, json!([listed(&phone), listed(&third)])).await;
    let asking = lab.ask("echo one");
    let card = lab.card().await;
    let mut presses = Presses { card, number: 0 };
    let all = json!([
        listed(&phone),
        endorsed(&tablet, &[&phone]),
        endorsed(&third, &[&phone, &tablet])
    ]);
    lab.known(all.clone()).await;
    let agent = tokio::spawn(finishing(asking));
    let denied = press(&tablet, &presses.card, "deny", 100);
    assert_eq!(lab.answer(&denied).await, "applied");
    agent.await.unwrap();

    // The tablet, that came by a signature, and the third one, that was here
    // before, are revoked. The hub shows the signatures again.
    let mut asking = lab.ask("echo two");
    presses.card = lab.card().await;
    lab.known(json!([listed(&phone)])).await;
    lab.known(all.clone()).await;
    presses.refused(&mut lab, &tablet, "the tablet").await;
    presses.refused(&mut lab, &third, "the third one").await;
    lab.again(&all).await;
    presses.refused(&mut lab, &tablet, "over a new link").await;
    assert!(asking.waits());
    lab.site.stop("TERM");
    lab.site.start();
    lab.again(&all).await;
    let _second = lab.ask("echo three");
    presses.card = lab.card().await;
    presses.refused(&mut lab, &tablet, "after a restart").await;
    presses.refused(&mut lab, &third, "after a restart").await;

    // Who was revoked vouches for nobody, not even with what it signed before.
    let late = device(hub_id(), 4);
    lab.known(json!([listed(&phone), endorsed(&late, &[&tablet, &third])]))
        .await;
    presses
        .refused(&mut lab, &late, "vouched for by revoked ones")
        .await;
    lab.known(json!([
        listed(&phone),
        endorsed(&tablet, &[&phone]),
        endorsed(&late, &[&tablet])
    ]))
    .await;
    presses
        .refused(&mut lab, &late, "vouched for by one the hub shows again")
        .await;
    // The owner at this host can.
    let accept = lab
        .site
        .host
        .command(["devices", "accept", "device 2"])
        .output()
        .unwrap();
    assert!(accept.status.success(), "{accept:?}");
}

/// The hub names its key like the digits that the owner is about to type.
#[tokio::test(flavor = "multi_thread")]
async fn typed_digits_are_never_taken_as_a_name() {
    let [phone, evil] = [1, 9].map(|seed| device(hub_id(), seed));
    let mut lab = Lab::new(SATELLITE, json!([listed(&phone)])).await;
    refuses(&mut lab, &[]).await;
    let mut named = listed(&evil);
    let digits = "1299 5AF0 33A9 30D4";
    named["name"] = json!(digits);
    lab.known(json!([listed(&phone), named])).await;
    refuses(&mut lab, &[&evil]).await;
    let accept = |wanted: &[&str]| {
        let words = ["devices", "accept"].iter().chain(wanted).copied();
        let done = lab.site.host.command(words).output().unwrap();
        (
            done.status.success(),
            String::from_utf8(done.stderr).unwrap(),
        )
    };
    for wanted in [
        &[digits][..],
        &["1299", "5AF0", "33A9", "30D4"],
        &["12995af033a930d4"],
    ] {
        let (accepted, said) = accept(wanted);
        assert!(
            !accepted && said.contains("the hub lists other keys"),
            "{said}"
        );
    }
    let listed = lab.site.host.json("devices").0;
    assert_eq!(listed[1]["accepted"], false);
    // Its own digits do, in any writing.
    let digits = listed[1]["check"].as_str().unwrap().to_lowercase();
    assert!(accept(&digits.split(' ').collect::<Vec<_>>()).0);
    assert_eq!(lab.site.host.json("devices").0[1]["accepted"], true);
}

/// A long list of signatures costs the satellite little time.
#[tokio::test(flavor = "multi_thread")]
async fn many_worthless_signatures_do_not_stop_it() {
    let phones: Vec<Phone> = (1..=32).map(|seed| device(hub_id(), seed)).collect();
    let known = Value::Array(phones[..16].iter().map(listed).collect());
    let mut lab = Lab::new(SATELLITE, known).await;
    let mut asking = lab.ask("echo one");
    let card = lab.card().await;
    let junk = sign(&phones[0].presence, b"something else");
    let signed: Vec<_> = phones.iter().map(|by| (by, junk.clone())).collect();
    let mut list: Vec<Value> = phones[..16].iter().map(listed).collect();
    list.extend(phones[16..].iter().map(|one| with(one, &signed)));
    let began = std::time::Instant::now();
    for number in 0..4 {
        lab.known(json!(list)).await;
        let answer = press(&phones[20], &card, "allow", number);
        assert_eq!(lab.answer(&answer).await, "unauthorized");
    }
    // Four times 256 signatures, in a build without optimisation.
    assert!(
        began.elapsed() < Duration::from_secs(12),
        "{:?}",
        began.elapsed()
    );
    assert!(asking.waits());
}

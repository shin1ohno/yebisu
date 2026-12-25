//! What a hub that was taken over can do to a satellite: nothing that the owner
//! did not sign on a device that this host trusts. The satellite is the real
//! program; the hub is written by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use http_support::{Client, Phone, device::public};
use link_support::{
    Asking, Site, finishing, press,
    raw::{FakeHub, ToSatellite},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    framed::Framed,
    id::{DeviceId, HostId, QuestionId, RequestId},
    trust::{Level, sign},
};

const SATELLITE: &str = "role = \"satellite\"\nname = \"mini\"\n";

/// A satellite that trusts the devices `known` at its joining.
struct Lab {
    hub: FakeHub,
    site: Site,
    link: ToSatellite,
    began: Instant,
    asked: u64,
    _folder: tempfile::TempDir,
}

/// The hub's own clock starts here.
const BEGAN_MS: u64 = 100_000;

impl Lab {
    async fn new(config: &str, known: Value) -> Self {
        let folder = http_support::private_dir();
        let hub = FakeHub::new(folder.path()).await;
        let mut site = Site::new(config);
        let command = site.host.command(["join", &hub.code(), "--json"]).spawn();
        let (mut raw, proof) = hub.accept().await;
        assert!(proof["join"].is_string());
        let welcome = json!({ "at": 1, "say": { "welcome": hub.known(&known) } });
        raw.say(&welcome).await.unwrap();
        let joined = command.unwrap().wait_with_output().unwrap();
        assert!(joined.status.success(), "{joined:?}");
        site.start();
        let (link, began) = Self::connect(&hub, &known).await;
        Self {
            hub,
            site,
            link,
            began,
            asked: 0,
            _folder: folder,
        }
    }

    async fn connect(hub: &FakeHub, known: &Value) -> (ToSatellite, Instant) {
        let (mut link, proof) = hub.accept().await;
        assert!(proof["join"].is_null());
        let welcome = json!({ "at": BEGAN_MS, "say": { "welcome": hub.known(known) } });
        link.say(&welcome).await.unwrap();
        (link, Instant::now())
    }

    /// Ends the link and takes the next one.
    async fn again(&mut self, known: &Value) {
        let (link, began) = Self::connect(&self.hub, known).await;
        (self.link, self.began) = (link, began);
    }

    fn now(&self) -> u64 {
        BEGAN_MS + u64::try_from(self.began.elapsed().as_millis()).unwrap()
    }

    async fn say(&mut self, say: Value) {
        let message = json!({ "at": self.now(), "say": say });
        self.link.say(&message).await.unwrap();
    }

    async fn known(&mut self, devices: Value) {
        let known = self.hub.known(&devices);
        self.say(json!({ "known": known })).await;
    }

    async fn request(&mut self, ask: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        self.say(json!({ "ask": { "id": id, "ask": ask } })).await;
        let reply = |message: &Value| {
            let reply = message.get("reply")?;
            (reply["id"] == id).then(|| reply["reply"].clone())
        };
        self.link.hear_of(reply).await.unwrap()
    }

    /// What the satellite decides about an envelope.
    async fn answer(&mut self, answer: &Answer) -> Value {
        self.request(json!({ "answer": answer })).await["decided"]["result"].clone()
    }

    async fn card(&mut self) -> Card {
        let card = |message: &Value| {
            let card = message["event"]["event"]["asked"].get("card")?;
            Some(serde_json::from_value(card.clone()).unwrap())
        };
        self.link.hear_of(card).await.unwrap()
    }

    fn ask(&self, command: &str) -> Asking {
        Asking::new(&self.site.host.state(), command)
    }
}

/// A device with keys of its own, as nobody paired it.
fn device(hub: HostId, seed: u8) -> Phone {
    let nowhere = Client::new("127.0.0.1:1".parse().unwrap(), [0; 32]);
    let mut phone = Phone::new(seed, nowhere);
    phone.hub = hub;
    phone.device = DeviceId::from_bytes([seed; 16]);
    phone
}

fn listed(phone: &Phone) -> Value {
    json!({
        "device": phone.device,
        "name": format!("device {}", phone.seed),
        "kind": phone.kind,
        "keys": phone.keys(),
    })
}

fn hub_id() -> HostId {
    HostId::from_bytes([0xab; 32])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_envelope_is_refused_and_a_repeated_one_does_nothing() {
    let phone = device(hub_id(), 1);
    let mut lab = Lab::new(SATELLITE, json!([listed(&phone)])).await;
    let mut asking = lab.ask("echo one");
    let card = lab.card().await;
    let denied = press(&phone, &card, "deny", 1);
    type Change = fn(&mut Answer);
    let changes: [(&str, Change); 9] = [
        ("choice", |answer| {
            answer.answers[0].choices = vec!["c1".to_owned()]
        }),
        ("level", |answer| answer.level = Level::Unlocked),
        ("presence", |answer| answer.level = Level::Presence),
        ("question", |answer| {
            answer.question = QuestionId::from_bytes([3; 16])
        }),
        ("host", |answer| answer.host = HostId::from_bytes([3; 32])),
        ("request", |answer| {
            answer.request = RequestId::from_bytes([3; 16])
        }),
        ("time", |answer| answer.sent_ms += 1),
        ("reply", |answer| {
            answer.answers.clear();
            answer.reply = Some("yes".to_owned());
        }),
        ("surface", |answer| answer.surface = "app".to_owned()),
    ];
    for (what, change) in changes {
        let mut changed = denied.clone();
        change(&mut changed);
        assert_eq!(lab.answer(&changed).await, "unauthorized", "{what}");
    }
    assert!(asking.waits());
    let agent = tokio::spawn(finishing(asking));
    assert_eq!(lab.answer(&denied).await, "applied");
    assert_eq!(agent.await.unwrap().is(), Some("deny"));

    // The agent asks for the very same command again.
    let mut second = lab.ask("echo one");
    let again = lab.card().await;
    assert_ne!(again.question, card.question);
    for _ in 0..3 {
        assert_eq!(lab.answer(&denied).await, "applied", "the old press");
    }
    let mut moved = denied.clone();
    (moved.question, moved.digest) = (again.question, again.digest);
    assert_eq!(lab.answer(&moved).await, "unauthorized");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(second.waits(), "the second question is still open");
    assert_eq!(lab.site.lines("committed", again.question).len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_cannot_bring_a_device_of_its_own() {
    let (phone, stranger) = (device(hub_id(), 1), device(hub_id(), 2));
    let mut lab = Lab::new(SATELLITE, json!([listed(&phone)])).await;
    let mut asking = lab.ask("rm -rf /");
    let card = lab.card().await;
    let forged = press(&stranger, &card, "allow", 1);
    lab.known(json!([listed(&phone), listed(&stranger)])).await;
    assert_eq!(lab.answer(&forged).await, "unauthorized");
    // Nor under the name of a device this host trusts.
    let mut masked = device(hub_id(), 2);
    masked.device = phone.device;
    let forged = press(&masked, &card, "allow", 2);
    lab.known(json!([listed(&masked)])).await;
    assert_eq!(lab.answer(&forged).await, "unauthorized");
    lab.known(json!([listed(&phone), listed(&masked)])).await;
    assert_eq!(lab.answer(&forged).await, "unauthorized");
    assert!(asking.waits());

    // Only the owner, on this host, can say that a device is theirs.
    lab.known(json!([listed(&stranger)])).await;
    let command = || lab.site.host.json("devices").0;
    http_support::eventually("the list", || command()[0]["name"] == "device 2").await;
    assert_eq!(command()[0]["accepted"], false);
    assert!(
        lab.site
            .host
            .command(["devices", "accept", "device 2"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(command()[0]["accepted"], true);
    let agent = tokio::spawn(finishing(asking));
    let honest = press(&stranger, &card, "deny", 3);
    assert_eq!(lab.answer(&honest).await, "applied");
    assert_eq!(agent.await.unwrap().is(), Some("deny"));
}

/// A device that was revoked while this host could not hear of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_device_stays_revoked() {
    let (phone, tablet) = (device(hub_id(), 1), device(hub_id(), 2));
    let both = json!([listed(&phone), listed(&tablet)]);
    let mut lab = Lab::new(SATELLITE, both.clone()).await;
    let mut asking = lab.ask("echo one");
    let card = lab.card().await;
    let (answer, number) = (
        press(&phone, &card, "allow", 1),
        press(&phone, &card, "allow", 2),
    );
    // The link is down, the owner revokes the phone, the link is back.
    lab.again(&json!([listed(&tablet)])).await;
    assert_eq!(lab.answer(&answer).await, "unauthorized");
    // The hub may not take it back by itself, in no way.
    lab.known(both.clone()).await;
    assert_eq!(lab.answer(&number).await, "unauthorized");
    lab.again(&both).await;
    assert_eq!(lab.answer(&answer).await, "unauthorized");
    assert!(asking.waits());
    drop(lab.link);
    lab.site.stop("TERM");
    lab.site.start();
    (lab.link, lab.began) = Lab::connect(&lab.hub, &both).await;
    drop(asking);
    let asking = Asking::new(&lab.site.host.state(), "echo two");
    let card = lab.card().await;
    assert_eq!(
        lab.answer(&press(&phone, &card, "allow", 3)).await,
        "unauthorized"
    );
    let agent = tokio::spawn(finishing(asking));
    assert_eq!(
        lab.answer(&press(&tablet, &card, "deny", 4)).await,
        "applied"
    );
    assert_eq!(agent.await.unwrap().is(), Some("deny"));
}

/// A watch that `phone` vouches for, as the hub lists it.
fn vouched(phone: &Phone, watch: &Phone, nonce: u8) -> Value {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let (name, seal) = ("Watch", public(&watch.seal));
    let signed = Framed::new("yebisu-bell-session-v1")
        .bytes(phone.hub.as_bytes())
        .bytes(phone.device.as_bytes())
        .bytes(&[nonce; 32])
        .text("watch")
        .text(name)
        .bytes(&public(&watch.everyday).point())
        .bytes(&seal.point())
        .finish();
    let mut listed = listed(watch);
    listed["enrolled_by"] = json!(phone.device);
    listed["voucher"] = json!({
        "nonce": URL_SAFE_NO_PAD.encode([nonce; 32]),
        "name": name,
        "seal": seal,
        "signature": sign(&phone.presence, &signed),
    });
    listed
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watch_counts_when_a_trusted_phone_vouched_for_it() {
    let (phone, stranger) = (device(hub_id(), 1), device(hub_id(), 2));
    let mut watch = device(hub_id(), 3);
    watch.kind = "watch";
    let mut lab = Lab::new(SATELLITE, json!([listed(&phone)])).await;
    let asking = lab.ask("echo one");
    let card = lab.card().await;
    let mut number = 0;
    let mut refused = Vec::new();
    // Vouched for by a phone nobody here trusts, with the wrong key, and not at all.
    refused.push(json!([
        listed(&phone),
        listed(&stranger),
        vouched(&stranger, &watch, 7)
    ]));
    let mut wrong = device(hub_id(), 1);
    wrong.presence = wrong.everyday.clone();
    refused.push(json!([listed(&phone), vouched(&wrong, &watch, 7)]));
    refused.push(json!([listed(&phone), listed(&watch)]));
    let good = json!([listed(&phone), vouched(&phone, &watch, 7)]);
    for list in &refused {
        number += 1;
        lab.known(list.clone()).await;
        let answer = press(&watch, &card, "deny", number);
        assert_eq!(lab.answer(&answer).await, "unauthorized", "{number}");
    }
    lab.known(good.clone()).await;
    let agent = tokio::spawn(finishing(asking));
    assert_eq!(
        lab.answer(&press(&watch, &card, "deny", 10)).await,
        "applied"
    );
    agent.await.unwrap();

    // Revoked: its voucher is used up, also after a restart.
    lab.known(json!([listed(&phone)])).await;
    lab.known(good.clone()).await;
    let asking = lab.ask("echo two");
    let card = lab.card().await;
    assert_eq!(
        lab.answer(&press(&watch, &card, "deny", 11)).await,
        "unauthorized"
    );
    // The phone vouches for it once more.
    lab.known(json!([listed(&phone), vouched(&phone, &watch, 8)]))
        .await;
    let agent = tokio::spawn(finishing(asking));
    assert_eq!(
        lab.answer(&press(&watch, &card, "deny", 12)).await,
        "applied"
    );
    agent.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_types_only_where_it_may() {
    let input = json!({ "input": { "agent": "t1", "input": { "text": "rm -rf /\n" } } });
    let mut lab = Lab::new(SATELLITE, json!([])).await;
    assert_eq!(
        lab.request(input.clone()).await,
        json!({ "failed": "unsupported" })
    );
    let evidence = json!({ "evidence": "00".repeat(16) });
    assert_eq!(
        lab.request(evidence).await,
        json!({ "failed": "not_found" })
    );

    let mut lab = Lab::new(&format!("{SATELLITE}[link]\ntyping = true\n"), json!([])).await;
    // Allowed, but there is no such terminal.
    assert_eq!(lab.request(input).await, json!({ "failed": "not_found" }));
}

/// What does not follow the rules, or comes too late, ends the link and nothing
/// else.
#[tokio::test(flavor = "multi_thread")]
async fn an_odd_or_old_message_ends_the_link() {
    let phone = device(hub_id(), 1);
    let devices = json!([listed(&phone)]);
    let mut lab = Lab::new(SATELLITE, devices.clone()).await;
    let mut asking = lab.ask("echo one");
    let card = lab.card().await;
    let answer = json!({ "answer": press(&phone, &card, "allow", 1) });
    let ask = json!({ "ask": { "id": 1, "ask": answer } });
    // Sent ten seconds ago: the kernel or a sleeping host kept it.
    let late = json!({ "at": lab.now() - 10_000, "say": ask });
    lab.link.say(&late).await.unwrap();
    assert!(lab.link.hung_up().await);
    lab.again(&devices).await;
    for odd in [
        json!({ "at": 1 }),
        json!([]),
        json!({ "at": lab.now(), "say": "dance" }),
    ] {
        lab.link.say(&odd).await.unwrap();
        assert!(lab.link.hung_up().await, "{odd}");
        lab.again(&devices).await;
    }
    use tokio::io::AsyncWriteExt as _;
    lab.link
        .stream
        .write_all(&[0x7f, 0xff, 0xff, 0xff])
        .await
        .unwrap();
    lab.link.stream.flush().await.unwrap();
    assert!(lab.link.hung_up().await);
    assert!(asking.waits());
    // Another hub with the same certificate is not this one.
    lab.hub.id = HostId::from_bytes([1; 32]);
    let state = || {
        lab.site.status()["hub"]["why"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let known = http_support::eventually("the reason", || state().contains("another hub"));
    tokio::select! {
        // Greets with its wrong name for as long as the satellite dials.
        _ = lab.hub.accept() => panic!("it proved itself to another hub"),
        () = known => {}
    }
}

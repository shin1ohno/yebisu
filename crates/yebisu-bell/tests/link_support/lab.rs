//! A satellite as the real program, and a hub that says what a test wants.

use super::{
    Asking, Site,
    raw::{FakeHub, ToSatellite},
};
use crate::http_support::{Client, Phone, device::public};
use serde_json::{Value, json};
use std::time::Instant;
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    id::{DeviceId, HostId},
};

pub const SATELLITE: &str = "role = \"satellite\"\nname = \"mini\"\n";

/// A satellite that trusts the devices `known` at its joining.
pub struct Lab {
    pub hub: FakeHub,
    pub site: Site,
    pub link: ToSatellite,
    pub began: Instant,
    pub asked: u64,
    _folder: tempfile::TempDir,
}

/// The hub's own clock starts here.
const BEGAN_MS: u64 = 100_000;

impl Lab {
    pub async fn new(config: &str, known: Value) -> Self {
        let folder = crate::http_support::private_dir();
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

    pub async fn connect(hub: &FakeHub, known: &Value) -> (ToSatellite, Instant) {
        let (mut link, proof) = hub.accept().await;
        assert!(proof["join"].is_null());
        let welcome = json!({ "at": BEGAN_MS, "say": { "welcome": hub.known(known) } });
        link.say(&welcome).await.unwrap();
        (link, Instant::now())
    }

    /// Ends the link and takes the next one.
    pub async fn again(&mut self, known: &Value) {
        let (link, began) = Self::connect(&self.hub, known).await;
        (self.link, self.began) = (link, began);
    }

    pub fn now(&self) -> u64 {
        BEGAN_MS + u64::try_from(self.began.elapsed().as_millis()).unwrap()
    }

    pub async fn say(&mut self, say: Value) {
        let message = json!({ "at": self.now(), "say": say });
        self.link.say(&message).await.unwrap();
    }

    pub async fn known(&mut self, devices: Value) {
        let known = self.hub.known(&devices);
        self.say(json!({ "known": known })).await;
    }

    pub async fn request(&mut self, ask: Value) -> Value {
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
    pub async fn answer(&mut self, answer: &Answer) -> Value {
        self.request(json!({ "answer": answer })).await["decided"]["result"].clone()
    }

    pub async fn card(&mut self) -> Card {
        let card = |message: &Value| {
            let card = message["event"]["event"]["asked"].get("card")?;
            Some(serde_json::from_value(card.clone()).unwrap())
        };
        self.link.hear_of(card).await.unwrap()
    }

    pub fn ask(&self, command: &str) -> Asking {
        Asking::new(&self.site.host.state(), command)
    }
}

/// A device with keys of its own, as nobody paired it.
pub fn device(hub: HostId, seed: u8) -> Phone {
    let nowhere = Client::new("127.0.0.1:1".parse().unwrap(), [0; 32]);
    let mut phone = Phone::new(seed, nowhere);
    phone.hub = hub;
    phone.device = DeviceId::from_bytes([seed; 16]);
    phone
}

pub fn listed(phone: &Phone) -> Value {
    json!({
        "device": phone.device,
        "name": format!("device {}", phone.seed),
        "kind": phone.kind,
        "keys": phone.keys(),
        "seal": public(&phone.seal),
    })
}

pub fn hub_id() -> HostId {
    HostId::from_bytes([0xab; 32])
}

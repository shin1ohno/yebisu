//! A phone or a watch: its keys and what it sends.

use super::Client;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::ecdsa::SigningKey;
use serde_json::{Value, json};
use yebisu_bell::http::Server;
use yebisu_bell_core::{
    answer::{Answer, PartAnswer},
    card::Card,
    framed::{Framed, sha256},
    id::{DeviceId, HostId, RequestId},
    trust::{DeviceKeys, Level, PublicKey, sign},
};

pub fn key(seed: u8, role: u8) -> SigningKey {
    let mut bytes = [seed; 32];
    bytes[0] = role;
    SigningKey::from_slice(&bytes).unwrap()
}

pub fn public(key: &SigningKey) -> PublicKey {
    PublicKey::from_point(key.verifying_key().to_sec1_point(false).as_bytes()).unwrap()
}

pub struct Phone {
    pub seed: u8,
    pub kind: &'static str,
    pub everyday: SigningKey,
    pub presence: SigningKey,
    pub seal: SigningKey,
    pub client: Client,
    pub device: DeviceId,
    pub hub: HostId,
    pub token: String,
}

/// The token and the fingerprint of a pairing link.
pub fn link(link: &str) -> (String, String) {
    let (_, fragment) = link.split_once("/pair#t=").unwrap();
    let (token, fingerprint) = fragment.split_once("&fp=").unwrap();
    (token.to_owned(), fingerprint.to_owned())
}

pub fn request(number: u8) -> RequestId {
    RequestId::from_bytes([number; 16])
}

impl Phone {
    pub fn new(seed: u8, client: Client) -> Self {
        Self {
            seed,
            kind: "phone",
            everyday: key(seed, 1),
            presence: key(seed, 2),
            seal: key(seed, 3),
            client,
            device: DeviceId::from_bytes([0; 16]),
            hub: super::HOST,
            token: String::new(),
        }
    }

    pub fn keys(&self) -> DeviceKeys {
        DeviceKeys {
            everyday: public(&self.everyday),
            presence: (self.kind != "watch").then(|| public(&self.presence)),
        }
    }

    pub fn claim_body(&self, token: &str) -> Value {
        json!({
            "token": token,
            "name": format!("iPhone {}", self.seed),
            "kind": self.kind,
            "keys": self.keys(),
            "seal": public(&self.seal),
        })
    }

    pub async fn pair(&mut self, server: &Server) {
        let code = server.start_pairing(None).unwrap();
        let (token, _) = link(&code.link);
        let claim = self
            .client
            .post("/v1/pair/claim", &self.claim_body(&token))
            .await
            .ok();
        let digits = claim["code"].as_str().unwrap();
        self.device = server.approve(digits).await.unwrap();
    }

    /// A fresh challenge and the signature of `key` over it, with `more` after
    /// the fields every purpose has.
    pub async fn proof(&self, key: &SigningKey, more: &[&[u8]]) -> Value {
        let who = json!({ "device": self.device });
        let challenge = self.client.post("/v1/session/challenge", &who).await.ok();
        self.prove(&challenge, key, more)
    }

    /// What this device signs to vouch for `other`, written out like the others.
    pub fn vouches(&self, other: &Self) -> String {
        let keys = other.keys();
        let presence = keys.presence.as_ref().map(PublicKey::point);
        let signed = Framed::new("yebisu-bell-endorse-v1")
            .bytes(self.hub.as_bytes())
            .bytes(other.device.as_bytes())
            .bytes(&keys.everyday.point())
            .bytes(&presence.unwrap_or_default())
            .bytes(&public(&other.seal).point())
            .finish();
        sign(&self.presence, &signed)
    }

    /// Written out here instead of using the server's own function, so that
    /// both have to agree with the contract.
    pub fn prove(&self, challenge: &Value, key: &SigningKey, more: &[&[u8]]) -> Value {
        let nonce = URL_SAFE_NO_PAD
            .decode(challenge["nonce"].as_str().unwrap())
            .unwrap();
        let mut signed = Framed::new("yebisu-bell-session-v1")
            .bytes(self.hub.as_bytes())
            .bytes(self.device.as_bytes())
            .bytes(&nonce);
        for field in more {
            signed = signed.bytes(field);
        }
        json!({
            "challenge": challenge["challenge"],
            "signature": sign(key, &signed.finish()),
        })
    }

    pub async fn sign_in(&mut self) {
        let proof = self.proof(&self.everyday, &[]).await;
        let session = self.client.post("/v1/session", &proof).await.ok();
        self.token = session["token"].as_str().unwrap().to_owned();
    }

    pub async fn elevate(&self) -> super::Reply {
        let proof = self.proof(&self.presence, &[b"elevate"]).await;
        self.client
            .post_as("/v1/elevate", &self.token, &proof)
            .await
    }

    /// Everything a watch sends through its phone to be paired.
    pub async fn vouch(&self, watch: &Self) -> Value {
        self.vouch_as(watch, &format!("Watch {}", watch.seed)).await
    }

    pub async fn vouch_as(&self, watch: &Self, name: &str) -> Value {
        let (everyday, seal) = (public(&watch.everyday), public(&watch.seal));
        let mut body = self
            .proof(
                &self.presence,
                &[b"watch", name.as_bytes(), &everyday.point(), &seal.point()],
            )
            .await;
        body["name"] = json!(name);
        body["keys"] = json!({ "everyday": everyday });
        body["seal"] = json!(seal);
        body
    }

    /// The answer a press on choice `choice` of a one-part card sends.
    pub fn press(&self, card: &Card, choice: &str, level: Level, number: u8) -> Answer {
        self.signed(Answer {
            v: 1,
            device: self.device,
            level,
            question: card.question,
            host: card.host,
            digest: card.digest,
            answers: vec![PartAnswer {
                choices: vec![choice.to_owned()],
                text: None,
            }],
            reply: None,
            request: request(number),
            sent_ms: 1,
            surface: "phone".to_owned(),
            signature: String::new(),
        })
    }

    pub fn signed(&self, mut answer: Answer) -> Answer {
        let key = match answer.level {
            Level::Presence => &self.presence,
            Level::Locked | Level::Unlocked => &self.everyday,
        };
        answer.signature = sign(key, &answer.signed_bytes());
        answer
    }

    pub async fn answer(&self, answer: &Answer) -> Value {
        let body = serde_json::to_value(answer).unwrap();
        self.client.post("/v1/answer", &body).await.ok()
    }

    /// A signed batch of receipts, byte for byte as it is sent.
    pub fn receipts(&self, receipts: &str) -> String {
        let signed = Framed::new("yebisu-bell-receipt-v1")
            .bytes(self.hub.as_bytes())
            .bytes(self.device.as_bytes())
            .bytes(&sha256(receipts.as_bytes()))
            .finish();
        format!(
            r#"{{"v":1,"device":"{}","receipts":{receipts},"clock":{{"sent_ms":1000,"hub_ms":5100,"round_trip_ms":200}},"signature":"{}"}}"#,
            self.device,
            sign(&self.everyday, &signed)
        )
    }

    pub async fn state(&self) -> Value {
        self.client.get("/v1/state", &self.token).await.ok()
    }
}

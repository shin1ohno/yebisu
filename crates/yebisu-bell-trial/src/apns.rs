//! What one push request must look like: for Apple, and for the contract.

use hyper::http::request::Parts;
use hyper::{HeaderMap, Method};
use serde_json::{Value, json};

use crate::apple::header;
use crate::book::unix_ms;
use crate::evidence::Finding;
use crate::wire::card::{Card, collapse_id};
use crate::wire::frame::{from_uuid, hex, unb64, unhex};
use crate::wire::keys::{Key, verify};
use crate::wire::seal::{ALERT, open};

/// The owner's push key, as Apple knows it.
pub struct Provider {
    pub public: Vec<u8>,
    pub key_id: String,
    pub team_id: String,
    pub topic: String,
}

/// One request, opened with the device's own key.
#[derive(Default)]
pub struct Push {
    /// From `apns-id`, as 32 hex digits.
    pub id: String,
    /// The same number beside `sealed`.
    pub outer: String,
    pub sealed: Vec<u8>,
    pub kind: String,
    pub question: String,
    pub seq: u64,
    pub card: Option<Card>,
    pub is_brief: bool,
    plain: Option<Value>,
    payload: Option<Value>,
}

impl Push {
    pub fn read(headers: &HeaderMap, body: &[u8], seal: &Key) -> Self {
        let payload: Option<Value> = serde_json::from_slice(body).ok();
        let sealed = payload
            .as_ref()
            .and_then(|payload| unb64(payload["sealed"].as_str()?))
            .unwrap_or_default();
        let plain: Option<Value> =
            open(seal, ALERT, &sealed).and_then(|plain| serde_json::from_slice(&plain).ok());
        let text = |name: &str| {
            plain
                .as_ref()
                .and_then(|plain| plain[name].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            id: from_uuid(header(headers, "apns-id"))
                .map(|id| hex(&id))
                .unwrap_or_default(),
            outer: payload
                .as_ref()
                .and_then(|payload| payload["push"].as_str())
                .unwrap_or_default()
                .to_owned(),
            is_brief: plain
                .as_ref()
                .is_some_and(|plain| plain["brief"].is_object()),
            sealed,
            kind: text("type"),
            question: text("question"),
            seq: plain
                .as_ref()
                .and_then(|plain| plain["seq"].as_u64())
                .unwrap_or_default(),
            card: plain
                .as_ref()
                .and_then(|plain| serde_json::from_value(plain["card"].clone()).ok()),
            plain,
            payload,
        }
    }

    /// Where the push differs from the contract's section "Alerts".
    pub fn problems(&self, headers: &HeaderMap, body: &[u8]) -> Vec<Finding> {
        let mut found = Vec::new();
        let mut fault = |code: &str, text: String| found.push(Finding::fault(code, None, text));
        let (Some(payload), Some(plain)) = (&self.payload, &self.plain) else {
            fault(
                "push_sealed",
                "the device cannot open this push with the key it gave at pairing".into(),
            );
            return found;
        };
        if body.len() > 4096 {
            fault("push_size", format!("{} bytes", body.len()));
        }
        let is_same = plain["push"].as_str() == Some(&self.id) && self.outer == self.id;
        if plain["v"] != 1 || !is_same || self.id.is_empty() {
            fault(
                "push_plain",
                "v is not 1, or apns-id and the two push numbers differ".into(),
            );
        }
        let question = unhex::<16>(&self.question);
        let wanted = [
            ("apns-push-type", "alert".to_owned()),
            ("apns-priority", "10".to_owned()),
            (
                "apns-collapse-id",
                question.as_ref().map(collapse_id).unwrap_or_default(),
            ),
        ];
        let expiration = header(headers, "apns-expiration").parse::<u64>().ok();
        let aps = |body: &str, level: &str| {
            json!({
                "alert": { "title": "yebisu", "body": body }, "mutable-content": 1,
                "thread-id": "yebisu", "interruption-level": level,
            })
        };
        match self.kind.as_str() {
            "ask" => {
                let mut expected = aps("エージェントが待っています", "time-sensitive");
                expected["sound"] = json!("default");
                if payload["aps"] != expected {
                    fault("push_aps", "aps of a question differs".into());
                }
                if self.card.is_some() == self.is_brief {
                    fault("push_plain", "not exactly one of card and brief".into());
                }
                if let Some(card) = &self.card {
                    let expiry = card.expires_ms / 1000;
                    if expiration.is_none_or(|sent| sent.abs_diff(expiry) > 1) {
                        fault(
                            "push_header",
                            "apns-expiration is not the question's expiry".into(),
                        );
                    }
                    if card.question != self.question || !card.is_genuine() {
                        fault("card_digest", "card and digest do not match".into());
                    }
                }
                if !plain["result"].is_null() || plain["open"].as_u64().is_none_or(|n| n == 0) {
                    fault(
                        "push_plain",
                        "result or the number of open questions".into(),
                    );
                }
            }
            "gone" => {
                if payload["aps"] != aps("更新があります", "passive") {
                    fault("push_aps", "aps of an ended question differs".into());
                }
                // At least a day: the phone may be off for the night.
                let day = unix_ms() / 1000 + 86_400;
                if expiration.is_none_or(|sent| sent + 60 < day) {
                    fault("push_header", "a gone push expires within a day".into());
                }
                let reasons = [
                    "answered",
                    "answered_at_terminal",
                    "expired",
                    "withdrawn",
                    "unknown_question",
                ];
                if !reasons.iter().any(|reason| plain["result"] == *reason) || self.card.is_some() {
                    fault("push_plain", "a gone push has no reason, or a card".into());
                }
            }
            other => fault("push_plain", format!("unknown type {other:?}")),
        }
        for (name, value) in wanted {
            let sent = header(headers, name);
            if sent != value {
                fault(
                    "push_header",
                    format!("{name} is {sent:?} instead of {value:?}"),
                );
            }
        }
        // The names of Apple's own fields are all it may see besides `sealed`.
        let clear = payload.as_object().map(|fields| {
            fields
                .keys()
                .filter(|key| !matches!(key.as_str(), "aps" | "push" | "sealed"))
                .count()
        });
        if clear != Some(0) {
            fault("push_clear", "fields beside aps, push and sealed".into());
        }
        found
    }
}

/// How Apple itself would refuse the request, whatever the device.
pub fn refusal(parts: &Parts, body: &[u8], provider: &Provider) -> Option<(u16, &'static str)> {
    let headers = &parts.headers;
    let get = |name| header(headers, name);
    if parts.method != Method::POST {
        return Some((405, "MethodNotAllowed"));
    }
    if body.len() > 4096 {
        return Some((413, "PayloadTooLarge"));
    }
    if body.is_empty() || serde_json::from_slice::<Value>(body).is_err() {
        return Some((400, "PayloadEmpty"));
    }
    if get("apns-topic") != provider.topic {
        return Some((400, "TopicDisallowed"));
    }
    if get("apns-push-type").is_empty() {
        return Some((400, "InvalidPushType"));
    }
    if headers.contains_key("apns-id") && from_uuid(get("apns-id")).is_none() {
        return Some((400, "BadMessageId"));
    }
    if headers.contains_key("apns-expiration") && get("apns-expiration").parse::<u64>().is_err() {
        return Some((400, "BadExpirationDate"));
    }
    if headers.contains_key("apns-priority") && !matches!(get("apns-priority"), "1" | "5" | "10") {
        return Some((400, "BadPriority"));
    }
    if get("apns-collapse-id").len() > 64 {
        return Some((400, "BadCollapseId"));
    }
    match token_age(get("authorization"), provider) {
        None => Some((403, "InvalidProviderToken")),
        Some(age) if age > 3600 => Some((403, "ExpiredProviderToken")),
        Some(_) => None,
    }
}

/// Age in seconds of a valid provider token.
fn token_age(authorization: &str, provider: &Provider) -> Option<u64> {
    let (scheme, token) = authorization.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let (signed, signature) = token.rsplit_once('.')?;
    let (head, claims) = signed.split_once('.')?;
    let json = |part| serde_json::from_slice::<Value>(&unb64(part)?).ok();
    let (head, claims) = (json(head)?, json(claims)?);
    let right = head["alg"] == "ES256"
        && head["kid"] == provider.key_id.as_str()
        && claims["iss"] == provider.team_id.as_str()
        && verify(&provider.public, signed.as_bytes(), &unb64(signature)?);
    let issued = claims["iat"].as_u64()?;
    // A clock slightly ahead is allowed, as at Apple.
    (right && issued <= unix_ms() / 1000 + 60).then(|| (unix_ms() / 1000).saturating_sub(issued))
}

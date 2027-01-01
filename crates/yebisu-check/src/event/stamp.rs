//! An event with its place in the record, and the record as a file.
use super::Event;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, MapAccess, Visitor},
};
use serde_json::{Map, Value};
use std::fmt;

/// An event with its place in the record.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stamped {
    /// Milliseconds since the session began, from a monotonic clock.
    pub ms: u64,
    pub seq: u64,
    #[serde(flatten)]
    pub event: Event,
}

/// Read by hand for one reason: a stall used to write its length as a second
/// `ms`, which a derived reader refuses, and with it the whole record.
impl<'de> Deserialize<'de> for Stamped {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Line;
        impl<'de> Visitor<'de> for Line {
            type Value = Stamped;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an event with `ms` and `seq`")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Stamped, A::Error> {
                let (mut ms, mut seq) = (None, None);
                let mut rest = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "ms" if ms.is_none() => ms = Some(map.next_value()?),
                        "ms" => {
                            rest.insert("took".into(), map.next_value()?);
                        }
                        "seq" => seq = Some(map.next_value()?),
                        _ => {
                            rest.insert(key, map.next_value()?);
                        }
                    }
                }
                Ok(Stamped {
                    ms: ms.ok_or_else(|| A::Error::missing_field("ms"))?,
                    seq: seq.ok_or_else(|| A::Error::missing_field("seq"))?,
                    event: serde_json::from_value(Value::Object(rest)).map_err(A::Error::custom)?,
                })
            }
        }
        deserializer.deserialize_map(Line)
    }
}

/// Reads a record, one JSON object per line, and refuses one whose order or
/// numbering is broken.
pub fn parse_record(text: &str) -> crate::Result<Vec<Stamped>> {
    let mut events: Vec<Stamped> = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let event: Stamped = serde_json::from_str(line)?;
        if let Some(last) = events.last()
            && (event.seq != last.seq + 1 || event.ms < last.ms)
        {
            return Err(crate::Error::Order {
                previous: last.seq,
                found: event.seq,
            });
        }
        events.push(event);
    }
    Ok(events)
}

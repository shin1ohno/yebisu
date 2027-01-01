//! A step of a gesture as the card says it.
use crate::checks::Pattern;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// `"いま押します。"`, or `{"say": "いま押します。", "done": PATTERN}` for a step that
/// the record shows the end of. The card then points at the first step that is not
/// done, and its pill says that one.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub say: String,
    pub done: Option<Pattern>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Written {
    Plain(String),
    Followed(Followed),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Followed {
    say: String,
    done: Pattern,
}

impl Serialize for Line {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let say = self.say.clone();
        match self.done.clone() {
            None => Written::Plain(say),
            Some(done) => Written::Followed(Followed { say, done }),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Line {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Written::deserialize(deserializer)? {
            Written::Plain(say) => Self { say, done: None },
            Written::Followed(Followed { say, done }) => Self {
                say,
                done: Some(done),
            },
        })
    }
}

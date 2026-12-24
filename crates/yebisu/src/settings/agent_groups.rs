//! Settings › Sidebar › Group agents: the headings AGENTS is split under
//! (herdr-app issue 964). None, the default, is the one list in status order
//! and is not written; a value this build does not know loads as None.
use serde_json::{Map, Value};

const KEY: &str = "agent_groups";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AgentGroups {
    #[default]
    None,
    Space,
    Machine,
    /// What stands before the first colon of the agent's name.
    Name,
}

impl AgentGroups {
    pub(crate) const ALL: [Self; 4] = [Self::None, Self::Space, Self::Machine, Self::Name];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Space => "Space",
            Self::Machine => "Host",
            Self::Name => "Name",
        }
    }

    fn stored(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Space => "space",
            Self::Machine => "machine",
            Self::Name => "name",
        }
    }
}

pub(super) fn load(document: &Value) -> AgentGroups {
    let stored = document.get(KEY).and_then(Value::as_str);
    AgentGroups::ALL
        .into_iter()
        .find(|groups| Some(groups.stored()) == stored)
        .unwrap_or_default()
}

pub(super) fn save(document: &mut Map<String, Value>, groups: AgentGroups) {
    if groups == AgentGroups::None {
        document.remove(KEY);
    } else {
        document.insert(KEY.to_owned(), groups.stored().into());
    }
}

//! What a document tab says about its panes besides their terminals: the
//! names given to them with `pane.rename` (herdr-app #1401), and the panes
//! only the official app can draw, such as a mod's (herdr-app #1210). All
//! of it is another program's text: cleaned here, never written back.
use crate::shell::herdr2_frame::session::one_line;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Blocks {
    /// The name given to a terminal's pane, by the terminal's address.
    pub(crate) titles: BTreeMap<String, String>,
    /// The panes without a terminal, in tree order.
    pub(crate) others: Vec<OtherPane>,
    /// The tab's live terminals that are not drawn: its close ends them too.
    /// Known for the drawn space's tabs (`DocTabs::fill`).
    pub(crate) undrawn: Vec<String>,
}

/// A pane the iPad lists but cannot draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OtherPane {
    pub(crate) id: String,
    /// Its title, else the mod's name, else what kind of pane it is.
    pub(crate) name: String,
}

impl Blocks {
    /// Takes the `block` node `node`, whose terminal is `terminal`.
    pub(super) fn read(&mut self, node: &Map<String, Value>, terminal: Option<&str>) {
        let text = |value: Option<&Value>| {
            let text = value.and_then(Value::as_str).map(one_line);
            text.filter(|text| !text.is_empty())
        };
        let title = text(node.get("title"));
        if let Some(terminal) = terminal {
            if let Some(title) = title {
                self.titles.insert(terminal.to_owned(), title);
            }
            return;
        }
        let content = node.get("content").and_then(Value::as_object);
        // An empty pane has nothing to name.
        let Some((kind, value)) = content.and_then(|content| {
            let known = ["mod", "agent", "tab"].into_iter();
            let known = known.filter_map(|key| content.get_key_value(key));
            known.chain(content.iter()).next()
        }) else {
            return;
        };
        let named = (kind != "tab").then(|| text(Some(value))).flatten();
        self.others.push(OtherPane {
            id: text(node.get("id")).unwrap_or_default(),
            name: title
                .or(named)
                .unwrap_or_else(|| format!("{} pane", one_line(kind))),
        });
    }

    /// The name given to the pane of `terminal`.
    pub(crate) fn name_of(&self, terminal: Option<&String>) -> Option<&str> {
        self.titles.get(terminal?).map(String::as_str)
    }

    /// The panes of `others` as one line.
    pub(crate) fn others_line(&self) -> String {
        let names = self.others.iter().map(|pane| pane.name.as_str());
        one_line(&names.collect::<Vec<_>>().join(", "))
    }
}

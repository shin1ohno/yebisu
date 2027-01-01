//! Which terminal each tab of the shared layout shows on this iPad, and
//! whether it is zoomed (herdr-app #1606). The drawn space's tabs know it
//! themselves; this keeps it for every other space, and through a relaunch.
//! It is saved in the iPad's own file, never in the document.
use super::store::{Saved, Tab};
use serde_json::{Value, json};
use sheprd_backend::TerminalId;
use std::collections::BTreeMap;

/// The most tabs remembered: the layout file has a byte bound.
const MOST: usize = 128;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Shown {
    terminal: String,
    zoomed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct DocPanes(BTreeMap<String, Shown>);

impl DocPanes {
    /// `"doc_panes"` of the file; what is not understood is left out.
    pub(super) fn read(value: &Value) -> Self {
        let tabs = value["doc_panes"].as_object().into_iter().flatten();
        let shown = tabs.filter_map(|(tab, shown)| {
            let terminal = shown["terminal"].as_str()?.to_owned();
            let zoomed = shown["zoomed"].as_bool().unwrap_or(false);
            Some((tab.clone(), Shown { terminal, zoomed }))
        });
        Self(shown.take(MOST).collect())
    }

    pub(super) fn json(&self) -> Value {
        let tabs = self.0.iter().map(|(tab, shown)| {
            let shown = json!({"terminal": shown.terminal, "zoomed": shown.zoomed});
            (tab.clone(), shown)
        });
        Value::Object(tabs.collect())
    }

    /// Remembers the drawn `tabs`. One that shows its first terminal, not
    /// zoomed, needs no entry; one drawn as a lone pane says nothing.
    pub(super) fn note(&mut self, tabs: &[Tab]) {
        for tab in tabs.iter().filter(|tab| tab.layout.ids.len() > 1) {
            let layout = &tab.layout;
            let shown = layout.ids.get(layout.active);
            match shown.filter(|_| layout.active > 0 || layout.zoomed) {
                Some(terminal) if self.0.len() < MOST || self.0.contains_key(&tab.id) => {
                    let shown = Shown {
                        terminal: terminal.as_str().to_owned(),
                        zoomed: layout.zoomed,
                    };
                    self.0.insert(tab.id.clone(), shown);
                }
                Some(_) => {}
                None => {
                    self.0.remove(&tab.id);
                }
            }
        }
    }

    /// Forgets the tabs `known` does not hold any more.
    pub(super) fn retain(&mut self, known: impl Fn(&str) -> bool) {
        self.0.retain(|tab, _| known(tab));
    }

    /// The layout `tab` was left with, as far as it is remembered.
    pub(super) fn kept(&self, tab: &str) -> Option<Saved> {
        let shown = self.0.get(tab)?;
        Some(Saved {
            ids: vec![TerminalId::new(shown.terminal.clone()).ok()?],
            zoomed: shown.zoomed,
            ..Saved::default()
        })
    }
}

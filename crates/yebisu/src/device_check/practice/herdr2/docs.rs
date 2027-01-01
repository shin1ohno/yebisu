//! herdr-core's documents: named JSON values that clients share, each with a
//! version that a write must name. The official app keeps its spaces and tabs
//! in one of them, so a Herdr 2 host without it would look unlike any other.
use super::super::arrange::{Plan, Tab};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const APP: &str = "herdr-app";
/// herdr-core refuses larger values.
const MAX_BYTES: usize = 1 << 20;

pub(super) struct Docs(BTreeMap<String, (Value, u64)>);

impl Docs {
    /// The official app's document with one space and a tab for each of
    /// `terminals`, written as `version`.
    pub(super) fn new(terminals: &[&str], version: u64) -> Self {
        let tabs: Vec<Value> = terminals
            .iter()
            .enumerate()
            .map(|(index, terminal)| {
                // The official app's ids: a kind and 32 hex digits.
                let tab = format!("tb{:032x}", index + 1);
                let block = format!("p{:032x}", index + 1);
                json!({"id": tab, "name": terminal, "root": {
                "id": tab, "type": "row", "children": [
                    {"id": block, "type": "block", "content": {"terminal": terminal}}
                ]}})
            })
            .collect();
        let space = json!({"id": format!("sp{:032x}", 1), "name": "練習",
            "folder": "/practice", "tabs": tabs});
        let value = json!({"spaces": [space]});
        Self(BTreeMap::from([(APP.to_owned(), (value, version))]))
    }

    /// Writes the spaces of `plan` over the document; its name and version.
    pub(super) fn arrange(&mut self, plan: &Plan) -> (&'static str, u64) {
        let spaces: Vec<Value> = (plan.spaces.iter().zip(1..))
            .map(|(space, number)| {
                let tabs: Vec<Value> = space.tabs.iter().map(tab).collect();
                json!({"id": format!("sp{number:032x}"), "name": space.name,
                    "folder": "/practice", "tabs": tabs})
            })
            .collect();
        let version = self.version() + 1;
        let value = json!({"spaces": spaces});
        self.0.insert(APP.to_owned(), (value, version));
        (APP, version)
    }

    /// The version of the official app's document.
    pub(super) fn version(&self) -> u64 {
        self.0.get(APP).map_or(0, |(_, version)| *version)
    }

    /// The first column and row of `terminal` in its tab, from the sizes of the
    /// terminals beside it. A
    /// neighbour that is not on the screen takes no room. `None` when no tab
    /// has it.
    pub(super) fn place(
        &self,
        terminal: &str,
        sizes: &impl Fn(&str) -> Option<(u16, u16)>,
    ) -> Option<(u16, u16)> {
        let (value, _) = self.0.get(APP)?;
        let tabs = value["spaces"].as_array()?.iter();
        let mut tabs = tabs.flat_map(|space| space["tabs"].as_array().into_iter().flatten());
        tabs.find_map(|tab| place(&tab["root"], terminal, sizes))
    }

    pub(super) fn get(&self, name: &str) -> Value {
        let (value, version) = self.0.get(name).cloned().unwrap_or_default();
        json!({"value": value, "version": version})
    }

    /// Writes over `version` and returns the new one, or the refusal's kind.
    pub(super) fn set(
        &mut self,
        name: &str,
        value: &Value,
        version: u64,
    ) -> Result<u64, &'static str> {
        if value.to_string().len() > MAX_BYTES {
            return Err("invalid_params");
        }
        let current = self.0.get(name).map_or(0, |(_, version)| *version);
        if version != current {
            return Err("conflict");
        }
        self.0.insert(name.to_owned(), (value.clone(), version + 1));
        Ok(version + 1)
    }
}

/// A tab as the official app writes it: blocks in rows and columns. The panes
/// stand as on Herdr 1 (`herdr1::tree`), in columns of one width.
fn tab(tab: &Tab) -> Value {
    let id = format!("tb{:032x}", number(&tab.id));
    let block = |pane: &String| {
        json!({"id": format!("p{:032x}", number(pane)), "type": "block",
            "content": {"terminal": pane}})
    };
    let blocks: Vec<Value> = tab.panes.iter().map(block).collect();
    let children = match blocks.as_slice() {
        [one, two, three, rest @ ..] => {
            let middle = json!({"id": format!("s{:032x}", number(&tab.id)), "type": "column",
                "children": [two, three]});
            [&[one.clone(), middle], rest].concat()
        }
        few => few.to_vec(),
    };
    json!({"id": id, "name": tab.name, "root": {"id": id, "type": "row", "children": children}})
}

/// The digits of `p3` or `t2`.
fn number(id: &str) -> u32 {
    id.trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .unwrap_or_default()
}

type Cells = (u16, u16);

fn place(node: &Value, terminal: &str, sizes: &impl Fn(&str) -> Option<Cells>) -> Option<Cells> {
    if node["content"]["terminal"] == terminal {
        return Some((0, 0));
    }
    let (mut x, mut y) = (0, 0);
    for child in node["children"].as_array()? {
        if let Some((inner_x, inner_y)) = place(child, terminal, sizes) {
            return Some((x + inner_x, y + inner_y));
        }
        // One cell is the line between two panes. A neighbour that is not on
        // the screen leaves its room to this one.
        let Some((cols, rows)) = extent(child, sizes) else {
            continue;
        };
        if node["type"] == "column" {
            y += rows + 1;
        } else {
            x += cols + 1;
        }
    }
    None
}

fn extent(node: &Value, sizes: &impl Fn(&str) -> Option<Cells>) -> Option<Cells> {
    if let Some(terminal) = node["content"]["terminal"].as_str() {
        return sizes(terminal);
    }
    let children = node["children"].as_array()?;
    let all: Vec<Cells> = children
        .iter()
        .filter_map(|one| extent(one, sizes))
        .collect();
    let lines = u16::try_from(all.len().checked_sub(1)?).unwrap_or(0);
    let widths = all.iter().map(|(cols, _)| *cols);
    let heights = all.iter().map(|(_, rows)| *rows);
    Some(if node["type"] == "column" {
        (widths.max()?, heights.sum::<u16>() + lines)
    } else {
        (widths.sum::<u16>() + lines, heights.max()?)
    })
}

#[cfg(test)]
#[path = "docs_tests.rs"]
mod tests;

//! The last layout seen of each Herdr 1 tab.
//!
//! Herdr 1 sends cell rects only for the tab on the screen. This memory keeps
//! them, so the map of another tab shows its layout once the tab was opened.
//! It is a latest-state store in memory: nothing here is saved.
use crate::map::{MAP_PANES, drawable};
use crate::rect::PaneRect;
use crate::{Error, Result};
use std::collections::{HashSet, VecDeque};

/// The most tabs remembered; the one seen longest ago goes first.
pub const TABS: usize = 256;

/// The longest boot, tab or pane id kept, in bytes.
const ID_BYTES: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Tab {
    boot: String,
    tab: String,
    panes: Vec<(String, PaneRect)>,
}

/// The last drawable layout of up to `TABS` tabs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutMemory {
    /// The tab seen longest ago comes first.
    tabs: VecDeque<Tab>,
}

impl LayoutMemory {
    /// Keeps the rects of a tab the daemon drew, and says if they are new.
    /// A zoomed tab changes nothing: its frame holds one pane only. A layout
    /// that cannot be drawn is refused, and the last good one stays.
    pub fn remember(
        &mut self,
        boot: &str,
        tab: &str,
        panes: &[(String, PaneRect)],
        zoomed: bool,
    ) -> Result<bool> {
        if !usable(boot) || !usable(tab) {
            return Err(Error::Invalid("tab id"));
        }
        if zoomed {
            return Ok(false);
        }
        if panes.len() > MAP_PANES {
            return Err(Error::TooLarge {
                what: "pane layout",
                limit: MAP_PANES,
            });
        }
        let rects: Vec<PaneRect> = panes.iter().map(|(_, rect)| *rect).collect();
        let ids: HashSet<&str> = panes.iter().map(|(id, _)| id.as_str()).collect();
        if ids.len() != panes.len() || !ids.iter().all(|id| usable(id)) || !drawable(&rects) {
            return Err(Error::Invalid("pane layout"));
        }
        let old = self
            .position(boot, tab)
            .and_then(|index| self.tabs.remove(index));
        if let Some(old) = old
            && old.panes == panes
        {
            self.tabs.push_back(old);
            return Ok(false);
        }
        if self.tabs.len() >= TABS {
            self.tabs.pop_front();
        }
        self.tabs.push_back(Tab {
            boot: boot.to_owned(),
            tab: tab.to_owned(),
            panes: panes.to_vec(),
        });
        Ok(true)
    }

    /// The tab's last layout in the order of `panes`, or `None` unless it was
    /// seen in the same boot with exactly these panes.
    pub fn recall(
        &self,
        boot: &str,
        tab: &str,
        panes: &[String],
    ) -> Option<Vec<(String, PaneRect)>> {
        let seen = &self.tabs.get(self.position(boot, tab)?)?.panes;
        let asked: HashSet<&str> = panes.iter().map(String::as_str).collect();
        if asked.len() != panes.len() || panes.len() != seen.len() {
            return None;
        }
        panes
            .iter()
            .map(|id| seen.iter().find(|(known, _)| known == id).cloned())
            .collect()
    }

    /// Drops every tab of a boot that ended.
    pub fn forget(&mut self, boot: &str) {
        self.tabs.retain(|tab| tab.boot != boot);
    }

    /// How many tabs are remembered.
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// True when no tab is remembered.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    fn position(&self, boot: &str, tab: &str) -> Option<usize> {
        self.tabs
            .iter()
            .position(|seen| seen.tab == tab && seen.boot == boot)
    }
}

fn usable(id: &str) -> bool {
    !id.is_empty() && id.len() <= ID_BYTES
}

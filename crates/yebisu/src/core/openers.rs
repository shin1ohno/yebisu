//! Which tab each tab was opened from, so closing a tab just opened shows
//! the tab the user was on, as browsers do. Kept for the connection only.
use super::store::Tab;
use std::collections::BTreeMap;

/// More tabs than this were opened on one connection: the rest close to
/// their neighbour.
const MOST: usize = 1024;

#[derive(Default)]
pub(super) struct Openers(BTreeMap<String, String>);

impl Openers {
    /// `tab` was opened while the tab `from` was in use.
    pub(super) fn note(&mut self, tab: &str, from: Option<&str>) {
        if let Some(from) = from
            && self.0.len() < MOST
        {
            self.0.insert(tab.to_owned(), from.to_owned());
        }
    }

    /// The place in `tabs` of the tab that `tab` was opened from.
    pub(super) fn place(&self, tab: &str, tabs: &[Tab]) -> Option<usize> {
        let from = self.0.get(tab)?;
        tabs.iter().position(|other| other.id == *from)
    }

    /// The place in `tabs` of the tab to show now that `closed`, once at
    /// `index`, is not among them: the one it was opened from, else the one
    /// before it. A tab nothing is known about leaves its place to the next.
    pub(super) fn after(&self, closed: &str, index: usize, tabs: &[Tab]) -> usize {
        let next = if self.0.contains_key(closed) {
            self.place(closed, tabs)
                .unwrap_or_else(|| index.saturating_sub(1))
        } else {
            index
        };
        next.min(tabs.len().saturating_sub(1))
    }
}

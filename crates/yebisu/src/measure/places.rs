//! The controls a touch is told by, beside those that have a QA identifier of
//! their own (`qa_ax_ids.rs`): named the same way, and as constants, so that
//! no control can be told by a label. Which agent a control belongs to is a
//! number beside it.

// keep-sorted start
pub(crate) const DOCK: &str = "qa.dock";
pub(crate) const DOCK_ANSWER: &str = "qa.dock.answer";
pub(crate) const DOCK_CARD: &str = "qa.dock.card";
pub(crate) const DOCK_LATER: &str = "qa.dock.later";
pub(crate) const DOCK_MORE: &str = "qa.dock.more";
pub(crate) const DOCK_REPLY: &str = "qa.dock.reply";
pub(crate) const HOSTS: &str = "qa.hosts";
/// A key of the app's own row: told as a key, without its place.
pub(crate) const KEYS: &str = "qa.keyband";
pub(crate) const RAIL: &str = "qa.rail";
pub(crate) const RAIL_ITEM: &str = "qa.rail.item";
pub(crate) const SETTINGS: &str = "qa.settings";
pub(crate) const SIDEBAR: &str = "qa.sidebar";
pub(crate) const SIDEBAR_AGENT: &str = "qa.sidebar.agent";
pub(crate) const SIDEBAR_HOST: &str = "qa.sidebar.host";
pub(crate) const SIDEBAR_SPACE: &str = "qa.sidebar.space";
pub(crate) const STATUS: &str = "qa.status";
pub(crate) const TABS: &str = "qa.tabs";
pub(crate) const TABS_TAB: &str = "qa.tabs.tab";
pub(crate) const TERMINAL: &str = "qa.terminal";
pub(crate) const TITLE: &str = "qa.title";
pub(crate) const TITLE_BACK: &str = "qa.title.back";
pub(crate) const TITLE_NEXT: &str = "qa.title.next";
// keep-sorted end

/// Where nothing that has a name was hit.
pub(super) const ELSEWHERE: &str = "qa.elsewhere";

/// The name to write for a QA identifier: one that stands for a host, a space
/// or a row of a fixture is told as what it is, and a key as a key.
pub(super) fn plain(id: &'static str) -> &'static str {
    const PARTS: [(&str, &str); 12] = [
        // keep-sorted start
        ("qa.hosts.delete.", HOSTS),
        ("qa.hosts.edit.", HOSTS),
        ("qa.hosts.jump-line", HOSTS),
        ("qa.hosts.row.", HOSTS),
        ("qa.keyband", KEYS),
        ("qa.rail.current-space", RAIL_ITEM),
        ("qa.sidebar.core-agent", SIDEBAR_AGENT),
        ("qa.sidebar.current-agent", SIDEBAR_AGENT),
        ("qa.sidebar.current-space", SIDEBAR_SPACE),
        ("qa.sidebar.host.", SIDEBAR_HOST),
        ("qa.sidebar.offline-doc", SIDEBAR_SPACE),
        ("qa.tabs.current", TABS_TAB),
        // keep-sorted end
    ];
    let part = PARTS.iter().find(|(start, _)| id.starts_with(start));
    part.map_or(id, |(_, name)| name)
}

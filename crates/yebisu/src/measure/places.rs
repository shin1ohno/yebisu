//! The controls a touch is told by, beside those that have a QA identifier of
//! their own (`qa_ax_ids.rs`): named the same way, without the `qa.` that all
//! of those begin with, and as constants, so that no control can be told by a
//! label. Which agent a control belongs to is a
//! number beside it.

// keep-sorted start
pub(crate) const DOCK: &str = "dock";
pub(crate) const DOCK_ANSWER: &str = "dock.answer";
pub(crate) const DOCK_CARD: &str = "dock.card";
pub(crate) const DOCK_LATER: &str = "dock.later";
pub(crate) const DOCK_MORE: &str = "dock.more";
pub(crate) const DOCK_REPLY: &str = "dock.reply";
pub(crate) const HOSTS: &str = "hosts";
/// A key of the app's own row: told as a key, without its place.
pub(crate) const KEYS: &str = "keyband";
pub(crate) const RAIL: &str = "rail";
pub(crate) const RAIL_ITEM: &str = "rail.item";
pub(crate) const SETTINGS: &str = "settings";
pub(crate) const SIDEBAR: &str = "sidebar";
pub(crate) const SIDEBAR_AGENT: &str = "sidebar.agent";
pub(crate) const SIDEBAR_HOST: &str = "sidebar.host";
pub(crate) const SIDEBAR_SPACE: &str = "sidebar.space";
pub(crate) const STATUS: &str = "status";
pub(crate) const TABS: &str = "tabs";
pub(crate) const TABS_TAB: &str = "tabs.tab";
pub(crate) const TERMINAL: &str = "terminal";
pub(crate) const TITLE: &str = "title";
pub(crate) const TITLE_BACK: &str = "title.back";
pub(crate) const TITLE_NEXT: &str = "title.next";
// keep-sorted end

/// Where nothing that has a name was hit.
pub(super) const ELSEWHERE: &str = "elsewhere";

/// The name to write for a QA identifier, without what all begin with: one that stands for a host, a space
/// or a row of a fixture is told as what it is, and a key as a key.
pub(super) fn plain(id: &'static str) -> &'static str {
    const PARTS: [(&str, &str); 12] = [
        // keep-sorted start
        ("hosts.delete.", HOSTS),
        ("hosts.edit.", HOSTS),
        ("hosts.jump-line", HOSTS),
        ("hosts.row.", HOSTS),
        ("keyband", KEYS),
        ("rail.current-space", RAIL_ITEM),
        ("sidebar.core-agent", SIDEBAR_AGENT),
        ("sidebar.current-agent", SIDEBAR_AGENT),
        ("sidebar.current-space", SIDEBAR_SPACE),
        ("sidebar.host.", SIDEBAR_HOST),
        ("sidebar.offline-doc", SIDEBAR_SPACE),
        ("tabs.current", TABS_TAB),
        // keep-sorted end
    ];
    let id = id.strip_prefix("qa.").unwrap_or(id);
    let part = PARTS.iter().find(|(start, _)| id.starts_with(start));
    part.map_or(id, |(_, name)| name)
}

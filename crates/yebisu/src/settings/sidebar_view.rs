//! Which list the sidebar shows (docs/parity.md): the hosts with AGENTS, or
//! the Inbox. The switch above the list sets it; it is stored with the other
//! two-way choices (`input_options::FIELDS`) as `"sidebar_view": "inbox"`.
//! Hosts, the default, is not written.
use super::input_options::Field;

/// The sidebar's list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SidebarView {
    #[default]
    Hosts,
    Inbox,
}

/// The stored choice: `hosts` is the default and is not written.
pub(crate) const SIDEBAR_VIEW: Field = Field {
    key: "sidebar_view",
    off: "hosts",
    on: "inbox",
    default: false,
    get: |values| values.sidebar_view == SidebarView::Inbox,
    set: |values, inbox| {
        values.sidebar_view = if inbox {
            SidebarView::Inbox
        } else {
            SidebarView::Hosts
        }
    },
};

/// The HOSTS section folded by its heading; open, the default, is not
/// written.
pub(crate) const HOSTS_SECTION: Field = Field {
    key: "hosts_section",
    off: "open",
    on: "folded",
    default: false,
    get: |values| values.hosts_folded,
    set: |values, folded| values.hosts_folded = folded,
};

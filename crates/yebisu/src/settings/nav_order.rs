//! Settings › Sidebar: the order of the Hosts and Settings buttons at the
//! bottom of the sidebar and of its rail (#1179). Stored with the other
//! two-way choices (`input_options::FIELDS`) as `"nav_order":
//! "settings-first"`; Hosts first, the default, is not written. A choice of
//! the whole order can never lose a button.
use super::input_options::Field;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NavOrder {
    #[default]
    HostsFirst,
    SettingsFirst,
}

impl NavOrder {
    pub(crate) const ALL: [(Self, &'static str); 2] = [
        (Self::HostsFirst, "Hosts first"),
        (Self::SettingsFirst, "Settings first"),
    ];

    /// Hosts and Settings, given in the default order, as they are drawn.
    pub(crate) fn arrange<T>(self, mut buttons: Vec<T>) -> Vec<T> {
        if self == Self::SettingsFirst {
            buttons.reverse();
        }
        buttons
    }
}

pub(crate) const NAV_ORDER: Field = Field {
    key: "nav_order",
    off: "hosts-first",
    on: "settings-first",
    default: false,
    get: |values| values.nav_order == NavOrder::SettingsFirst,
    set: |values, settings_first| {
        values.nav_order = if settings_first {
            NavOrder::SettingsFirst
        } else {
            NavOrder::HostsFirst
        }
    },
};

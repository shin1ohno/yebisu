//! Transient status-bar state and Host/Space entry accounting.
use super::{ChromeState, EntryAction, EntryPoint, Place, host_menus};

#[derive(Debug, Default)]
pub(crate) struct ShortcutsState {
    pub(super) space_picker_open: bool,
    pub(super) status_detail_open: Option<super::status_detail::StatusDetailScope>,
    pub(crate) edit_host: Option<String>,
}

fn point(
    action: EntryAction,
    place: Place,
    enabled: bool,
    reason: Option<&'static str>,
) -> EntryPoint {
    EntryPoint {
        action,
        place,
        enabled,
        reason,
    }
}

/// Host and Space items remain available through menus and long press.
pub(crate) fn shortcuts_entry_points(state: &ChromeState) -> Vec<EntryPoint> {
    let mut out = Vec::new();
    let menus = host_menus::menu_bar(state, true);
    let long_press = host_menus::host_long_press(state)
        .into_iter()
        .chain(host_menus::space_long_press(state));
    let listed = menus
        .into_iter()
        .flat_map(|(_, entries)| entries)
        .map(|entry| (Place::MenuBar, entry))
        .chain(long_press.map(|entry| (Place::LongPress, entry)));
    for (place, entry) in listed {
        let action = match entry.item {
            host_menus::MenuItemId::Host(host_menus::HostMenuItem::Reconnect) => {
                EntryAction::Reconnect
            }
            host_menus::MenuItemId::Host(host_menus::HostMenuItem::Edit) => EntryAction::Hosts,
            host_menus::MenuItemId::Space(host_menus::SpaceMenuItem::NewTab) => EntryAction::NewTab,
            host_menus::MenuItemId::Host(host_menus::HostMenuItem::ForwardPort) => {
                EntryAction::ForwardPort
            }
            _ => continue,
        };
        out.push(point(action, place, entry.enabled, entry.reason));
    }
    out
}

//! TEMPORARY: the text fields that are entities of their own, with their own
//! focus handle, key listener and text input handler. The port leaves the
//! window's focus to them and keeps out of their keys. A field that moves to
//! the core gets a `FieldId` in `world` and leaves this list; with the last
//! one this file, `Surface::Foreign` and `InputPort::foreign` go.
use super::Surface;
use crate::app::Smoke;
use gpui::{App, FocusHandle, Window};

impl Smoke {
    /// The focus of the entity field that has the cursor, if one has.
    pub(super) fn foreign_field(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        let top = self
            .open_surfaces()
            .into_iter()
            .rfind(|surface| *surface != Surface::Foreign)?;
        match top {
            // One field that has the cursor for as long as it is on top.
            Surface::Forward => self
                .shell
                .forward_sheet
                .field
                .as_ref()
                .map(|field| field.read(cx).focus_handle()),
            // Fields the person taps.
            Surface::AddHost => self.shell.hosts_sheet.focused_entity_field(window, cx),
            Surface::Settings => self
                .host_entry_focus
                .clone()
                .filter(|focus| focus.is_focused(window)),
            Surface::Smoke
            | Surface::Find
            | Surface::Search
            | Surface::Rename
            | Surface::Palette
            | Surface::Hosts
            | Surface::DeleteHost
            | Surface::NewSpace
            | Surface::Foreign => None,
        }
    }
}

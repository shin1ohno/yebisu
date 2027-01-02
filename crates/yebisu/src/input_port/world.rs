//! What is open, as one value for the input core. Everything here is a pure
//! function of the app's state: a surface takes part by appearing in
//! `open_surfaces`, and a field by appearing in its layer.
use crate::{
    app::Smoke,
    input_target::Target,
    shell::{forward_sheet, rename},
};
use yebisu_input::{Arrival, Field, FieldId, Layer, LayerId, Options, World};

/// The surfaces that cover the terminal's cursor, in the order they are
/// drawn: a later one covers an earlier one. In-app menus are not here; they
/// take no keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Surface {
    /// The P0 rendering check, in place of the terminal.
    Smoke,
    Find,
    Search,
    Rename,
    Palette,
    Hosts,
    AddHost,
    DeleteHost,
    Forward,
    NewSpace,
    Settings,
}

impl Surface {
    pub(crate) const fn layer(self) -> LayerId {
        LayerId(self as u16)
    }
}

/// Every text field the core edits.
pub(crate) mod field {
    use super::FieldId;

    pub(crate) const SMOKE: FieldId = FieldId(1);
    pub(crate) const HOST: FieldId = FieldId(2);
    // The rest of the Add host sheet (`shell/hosts_sheet/fields.rs`).
    pub(crate) const HOST_OPTIONS: FieldId = FieldId(11);
    pub(crate) const HOST_ET: FieldId = FieldId(12);
    pub(crate) const HOST_NAME: FieldId = FieldId(13);
    pub(crate) const PORT: FieldId = FieldId(14);
    pub(crate) const SETTINGS_PATH: FieldId = FieldId(15);
    pub(crate) const RENAME: FieldId = FieldId(16);
    pub(crate) const FIND: FieldId = FieldId(17);
    pub(crate) const PALETTE: FieldId = FieldId(18);
    pub(crate) const SEARCH: FieldId = FieldId(19);
}

/// `user@host:port` of a saved name; the flow parses it.
const HOST_BYTES: usize = 1024;
const SMOKE_BYTES: usize = 4096;
/// What a host takes as one search; the palette and the sidebar's filter
/// share it.
const QUERY_BYTES: usize = sheprd_client::scrollback::MAX_SEARCH_QUERY_BYTES;

impl Smoke {
    /// Every open surface, the top one last.
    pub(crate) fn open_surfaces(&self) -> Vec<Surface> {
        let sheet = &self.shell.hosts_sheet;
        // A sheet of the first-run frame closes with the next draw once a
        // terminal opened behind it (`HostsSheetState::note_terminal`).
        let hosts = sheet.over_terminal || !self.terminal.open;
        [
            (Surface::Smoke, self.smoke_mode && !self.terminal.open),
            (Surface::Find, self.find_asked()),
            (Surface::Search, self.search_open()),
            (Surface::Rename, self.rename_open()),
            (Surface::Palette, self.actions.palette.is_open()),
            (Surface::Hosts, hosts && sheet.list_open),
            (Surface::AddHost, hosts && sheet.add.is_some()),
            (Surface::DeleteHost, hosts && sheet.delete.is_some()),
            (Surface::Forward, self.forward_sheet_open()),
            (Surface::NewSpace, self.new_space_open()),
            (Surface::Settings, self.settings_modal),
        ]
        .into_iter()
        .filter_map(|(surface, open)| open.then_some(surface))
        .collect()
    }

    pub(crate) fn top_surface(&self) -> Option<Surface> {
        self.open_surfaces().pop()
    }

    /// Whether keys and text are the terminal's: one is open and nothing
    /// covers it. It may still have no pane to send them to.
    pub(crate) fn terminal_has_keys(&self) -> bool {
        self.terminal.open && self.top_surface().is_none()
    }

    /// Whether a sheet covers a terminal: its shortcuts, menus and pointer
    /// are off.
    pub(crate) fn input_modal(&self) -> bool {
        self.settings_modal
            || self.hosts_sheet_modal()
            || self.forward_sheet_open()
            || self.new_space_open()
    }

    /// What the input core is told (docs/input-core.md, "The place").
    pub(crate) fn input_world(&self) -> World<Target> {
        let shown = self.shown_terminal();
        let options = &self.terminal.input.options;
        World {
            layers: self
                .open_surfaces()
                .into_iter()
                .map(|surface| self.input_layer(surface))
                .collect(),
            dest: shown.dest,
            answers: shown.answers,
            waits: shown.waits,
            reach: shown.reach,
            options: Options {
                option_is_alt: options.option_alt,
                command_is_control: options.command_control,
                // Which program asked for releases is known when a key goes
                // out, and not while a switch is on its way: the core gives
                // all of them, and `deliver` keeps those nobody waits for.
                report_all: true,
                arrival: if self.on_mac {
                    Arrival::NextTurn
                } else {
                    Arrival::AnyTime
                },
            },
        }
    }

    fn input_layer(&self, surface: Surface) -> Layer {
        let id = surface.layer();
        match surface {
            Surface::Smoke => Layer {
                id,
                fields: vec![Field::line(field::SMOKE, SMOKE_BYTES)],
                start: None,
            },
            Surface::AddHost => {
                // A job reads the host, and a trusted host is no longer
                // edited. The field keeps the cursor meanwhile, so a job's
                // reply never makes the keyboard come or go (YT-13).
                let enabled = self.host_editable() && !self.setup.busy;
                let host = Field {
                    enabled,
                    ..Field::line(field::HOST, HOST_BYTES)
                };
                Layer {
                    id,
                    fields: std::iter::once(host).chain(self.host_fields()).collect(),
                    start: enabled.then_some(field::HOST),
                }
            }
            Surface::Find => Layer::with_field(id, Field::line(field::FIND, QUERY_BYTES)),
            Surface::Palette => Layer::with_field(id, Field::line(field::PALETTE, QUERY_BYTES)),
            Surface::Search => Layer::with_field(id, Field::line(field::SEARCH, QUERY_BYTES)),
            Surface::Forward => Layer::with_field(id, forward_sheet::PORT_FIELD),
            Surface::Rename => Layer::with_field(id, rename::NAME_FIELD),
            Surface::Settings => Layer {
                id,
                fields: self.host_entry_input().into_iter().collect(),
                start: None,
            },
            _ => Layer::without_text(id),
        }
    }

    /// Whether the Add host flow still takes another host name.
    pub(crate) fn host_editable(&self) -> bool {
        let add = self.shell.hosts_sheet.add.as_ref();
        add.is_some_and(|session| session.flow.can_edit_host())
    }

    /// The text a field shows when its surface opens.
    pub(super) fn field_opens_with(&self, id: FieldId) -> &str {
        match id {
            field::HOST => &self.setup_target,
            field::SEARCH => self.sidebar_filter(),
            field::HOST_OPTIONS | field::HOST_ET | field::HOST_NAME => self.host_field_opens(id),
            field::SETTINGS_PATH => self.host_entry_path(),
            field::RENAME => self.rename_opens_with(),
            _ => "",
        }
    }

    /// Whether the text a field opens with is selected, so that typing
    /// replaces it.
    pub(super) const fn field_opens_selected(id: FieldId) -> bool {
        id.0 == field::RENAME.0
    }
}

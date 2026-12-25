//! Container-local draft ownership. Disk work is serialized off the UI thread.
pub(crate) mod after_copy;
pub(crate) mod agent_groups;
pub(crate) mod erase;
pub(crate) mod feel;
pub(crate) mod font;
pub(crate) mod input_options;
pub(crate) mod key_memory;
pub(crate) mod key_ops;
pub(crate) mod key_rows;
pub(crate) mod look;
pub(crate) mod nav_order;
pub(crate) mod pictures;
pub(crate) mod sidebar_density;
pub(crate) mod sidebar_look;
pub(crate) mod sidebar_view;
mod store;
pub(crate) mod terminal_look;
mod text_scale;
mod theme_file;
mod worker;

use crate::Result;
#[cfg(target_os = "ios")]
use herdr_uikit::BackgroundTask;
#[cfg(all(test, not(target_os = "ios")))]
use retry_tests::BackgroundTask;
use std::{path::PathBuf, sync::mpsc};
use worker::{Completion, Request};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Values {
    pub notifications: crate::notifications::Policy,
    pub theme: crate::theme_picker::Palette,
    pub host_theme: crate::theme_picker::ghostty::HostTheme,
    pub font: font::TerminalFont,
    pub compact: bool,
    pub margin: crate::input_geometry::TerminalMargin,
    pub terminal_priority: bool,
    pub board_hidden: bool,
    pub drag_select: bool,
    pub copy_on_select: bool,
    pub clear_after_copy: bool,
    // SH1-157 L1 (Q7, q7): Input options and Return, see input_options.rs.
    pub herdr_prefix: bool,
    pub use_server_keybindings: bool,
    pub option_alt: bool,
    pub command_control: bool,
    pub caret_anchor: bool,
    pub reconnect_automatic: bool,
    pub feel: feel::Feel,
    // Design fidelity plan Wave 0a: Settings › Sidebar, see sidebar_density.rs.
    pub sidebar_density: sidebar_density::SidebarDensity,
    // The Hosts / Inbox switch, see sidebar_view.rs.
    pub sidebar_view: sidebar_view::SidebarView,
    pub agent_groups: agent_groups::AgentGroups,
    pub hosts_folded: bool,
    /// Settings › Sidebar: closing a plain idle shell asks first (F25).
    pub ask_idle_shell: bool,
    pub nav_order: nav_order::NavOrder,
    /// Settings › Shortcuts: a tap shows the key that does the same.
    pub key_hints: bool,
    /// Settings › Shortcuts: moves repeat for a moment after the prefix.
    pub prefix_repeat: bool,
    /// Settings › Shortcuts: Vim gets the host's pane keys without a prefix.
    pub vim_moves: bool,
    /// Settings › Shortcuts: Control-J is the input method's.
    pub control_j_ime: bool,
    /// Settings › Input: programs may read the clipboard (OSC 52 `?`).
    pub clipboard_reads: bool,
    pub sidebar_look: sidebar_look::SidebarLook,
    /// Settings › Input: Control-V in an agent is the program's, no paste.
    pub control_v_program: bool,
    pub text_scale: crate::text_scale::TextScale,
    pub look: look::Look,
    pub typing_pulse: bool,
    /// Whether terminals of Herdr 2 attach with pictures (pictures.rs).
    pub pictures: bool,
    /// A flat shadow under each pane of a split (herdr-app #1517).
    pub pane_shadow: bool,
    pub terminal_look: terminal_look::TerminalLook,
}

impl Default for Values {
    fn default() -> Self {
        Self {
            notifications: Default::default(),
            font: font::TerminalFont::default(),
            theme: crate::theme_picker::Palette::default(),
            host_theme: Default::default(),
            compact: false,
            margin: Default::default(),
            terminal_priority: false,
            board_hidden: false,
            drag_select: true,
            copy_on_select: false,
            clear_after_copy: false,
            herdr_prefix: false,
            use_server_keybindings: true,
            option_alt: false,
            command_control: false,
            caret_anchor: false,
            reconnect_automatic: true,
            feel: Default::default(),
            sidebar_density: sidebar_density::SidebarDensity::default(),
            sidebar_view: sidebar_view::SidebarView::default(),
            agent_groups: Default::default(),
            hosts_folded: false,
            ask_idle_shell: true,
            nav_order: Default::default(),
            key_hints: true,
            prefix_repeat: false,
            vim_moves: false,
            control_j_ime: false,
            clipboard_reads: false,
            sidebar_look: Default::default(),
            control_v_program: false,
            text_scale: Default::default(),
            look: Default::default(),
            typing_pulse: false,
            pictures: true,
            pane_shadow: false,
            terminal_look: Default::default(),
        }
    }
}

// Edit tracking is independent of setting defaults (Drag defaults to true).
#[derive(Default)]
struct Edited {
    notifications: crate::notifications::Edits,
    theme: bool,
    host_theme: bool,
    font: font::Edits,
    cursor_style: bool,
    compact: bool,
    terminal_priority: bool,
    board_hidden: bool,
    drag_select: bool,
    copy_on_select: bool,
    agent_groups: bool,
    scroll_speed: bool,
    text_scale: bool,
    look: look::Edits,
    // One flag per input_options::FIELDS entry, in that order.
    choices: [bool; input_options::FIELDS.len()],
}

enum EditIntent {
    Snapshot,
    Density,
    Font(font::Key),
    /// A two-way choice (`input_options::FIELDS`) by its key.
    Choice(&'static str),
    TextScale,
    Look(look::Key),
}

/// What the settings sheet shows next to its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveStatus {
    Saving,
    Saved,
    Failed { reason: String, retry: bool },
}

pub(crate) struct SettingsHost {
    pub keys: key_ops::Owner,
    /// The key bar, in a file of its own.
    pub(crate) key_rows: key_rows::Owner,
    pub(crate) erase: erase::EraseState,
    pub draft: Values,
    pub error: Option<String>,
    revision: u64,
    saved: u64,
    loaded: bool,
    edited_before_load: Edited,
    blocked: bool,
    write_failed: bool,
    // Consumed only when a save is sent, never by an older completion.
    retry_requested: bool,
    in_flight: Option<u64>,
    sender: mpsc::SyncSender<Request>,
    receiver: mpsc::Receiver<Completion>,
    #[cfg(any(target_os = "ios", test))]
    background: Option<BackgroundTask>,
    // P11 owns the confirmation UI; no regeneration is executed in P10.
    regeneration_confirmed: bool,
    // SH1-157 L1: the host whose terminal view last received the stored
    // Input options and Return (settings_view.rs `sync_input_settings`).
    pub(crate) synced_target: Option<String>,
}
impl SettingsHost {
    pub fn open(root: PathBuf) -> Result<Self> {
        let (sender, receiver) = worker::start(root)?;
        Ok(Self {
            keys: key_ops::Owner::default(),
            key_rows: key_rows::Owner::default(),
            erase: erase::EraseState::default(),
            draft: Values::default(),
            error: None,
            revision: 0,
            saved: 0,
            loaded: false,
            edited_before_load: Edited::default(),
            blocked: false,
            write_failed: false,
            retry_requested: false,
            in_flight: None,
            sender,
            receiver,
            #[cfg(any(target_os = "ios", test))]
            background: None,
            regeneration_confirmed: false,
            synced_target: None,
        })
    }

    pub fn choose_theme(&mut self, palette: crate::theme_picker::Palette) {
        if !self.loaded {
            self.edited_before_load.theme = true;
            if self.draft.theme == palette {
                self.revision += 1;
                self.retry_requested = true;
            }
        }
        let mut values = self.draft.clone();
        values.theme = palette;
        values.host_theme.selected = false;
        self.edit(values);
    }

    pub fn edit(&mut self, values: Values) {
        self.edit_values(values, EditIntent::Snapshot);
    }

    // A density gesture resets both fields, even when the pending draft already
    // equals Regular. Polling snapshots must never acquire this explicit intent.
    pub(crate) fn edit_density(&mut self, values: Values) {
        self.edit_values(values, EditIntent::Density);
    }

    // Selecting the displayed default before Loaded still overrides the disk value.
    pub(crate) fn edit_font(&mut self, values: Values, key: font::Key) {
        self.edit_values(values, EditIntent::Font(key));
    }

    // Even the displayed Dense default is explicit when picked before loading.
    pub(crate) fn edit_sidebar_density(&mut self, values: Values) {
        self.edit_choice(values, &sidebar_density::SIDEBAR_DENSITY);
    }

    /// As `edit_sidebar_density`, for the two-way choice `field`.
    pub(crate) fn edit_choice(&mut self, values: Values, field: &input_options::Field) {
        self.edit_values(values, EditIntent::Choice(field.key));
    }

    // Choosing 100%, the value shown before Loaded, still overrides the file.
    pub(crate) fn edit_text_scale(&mut self, values: Values) {
        self.edit_values(values, EditIntent::TextScale);
    }

    // The same for how the app looks: the value shown can be the choice.
    pub(crate) fn edit_look(&mut self, values: Values, key: look::Key) {
        self.edit_values(values, EditIntent::Look(key));
    }

    fn edit_values(&mut self, values: Values, intent: EditIntent) {
        if let Err(error) = values.font.validate() {
            self.error = Some(error.to_string());
            return;
        }
        let pending_intent = !self.loaded && !matches!(intent, EditIntent::Snapshot);
        if !self.loaded {
            match intent {
                EditIntent::Density => {
                    self.edited_before_load.compact = true;
                    self.edited_before_load.font.mark(font::Key::Size);
                }
                EditIntent::Font(key) => self.edited_before_load.font.mark(key),
                EditIntent::TextScale => self.edited_before_load.text_scale = true,
                EditIntent::Look(key) => self.edited_before_load.look.choose(key),
                EditIntent::Snapshot | EditIntent::Choice(_) => {}
            }
        }
        if self.draft != values || pending_intent {
            if !self.loaded {
                self.edited_before_load
                    .notifications
                    .track(&self.draft.notifications, &values.notifications);
                self.edited_before_load.theme |= self.draft.theme != values.theme;
                self.edited_before_load.host_theme |= self.draft.host_theme != values.host_theme;
                self.edited_before_load
                    .font
                    .track(&self.draft.font, &values.font);
                self.edited_before_load.cursor_style |=
                    self.draft.terminal_look.cursor != values.terminal_look.cursor;
                self.edited_before_load.compact |= self.draft.compact != values.compact;
                self.edited_before_load.terminal_priority |=
                    self.draft.terminal_priority != values.terminal_priority;
                self.edited_before_load.board_hidden |=
                    self.draft.board_hidden != values.board_hidden;
            }
            if !self.loaded {
                let look = &mut self.edited_before_load.look;
                look.track(&self.draft.look, &values.look);
                self.edited_before_load.drag_select |= self.draft.drag_select != values.drag_select;
                self.edited_before_load.agent_groups |=
                    self.draft.agent_groups != values.agent_groups;
                self.edited_before_load.copy_on_select |=
                    self.draft.copy_on_select != values.copy_on_select;
                self.edited_before_load.scroll_speed |=
                    self.draft.feel.scroll_speed != values.feel.scroll_speed;
                for (edited, field) in self
                    .edited_before_load
                    .choices
                    .iter_mut()
                    .zip(input_options::FIELDS)
                {
                    *edited |= matches!(intent, EditIntent::Choice(key) if key == field.key)
                        || (field.get)(&self.draft) != (field.get)(&values);
                }
            }
            self.write_failed = false;
            self.retry_requested = true;
            self.draft = values;
            self.revision += 1;
            self.regeneration_confirmed = false;
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut applied = false;
        while let Ok(reply) = self.receiver.try_recv() {
            match reply {
                Completion::Loaded(result) => {
                    self.loaded = true;
                    match result {
                        Ok(values) => {
                            for (edited, field) in self
                                .edited_before_load
                                .choices
                                .iter()
                                .zip(input_options::FIELDS)
                            {
                                if !edited {
                                    (field.set)(&mut self.draft, (field.get)(&values));
                                }
                            }
                            self.edited_before_load
                                .notifications
                                .merge(&mut self.draft.notifications, values.notifications);
                            if !self.edited_before_load.host_theme {
                                self.draft.host_theme = values.host_theme;
                                // A built-in choice made meanwhile wins, and
                                // the stored palette stays one tap away.
                                self.draft.host_theme.selected &= !self.edited_before_load.theme;
                            }
                            if !self.edited_before_load.theme {
                                self.draft.theme = values.theme;
                            }
                            self.edited_before_load
                                .font
                                .merge(&mut self.draft.font, &values.font);
                            if !self.edited_before_load.cursor_style {
                                self.draft.terminal_look.cursor = values.terminal_look.cursor;
                            }
                            if !self.edited_before_load.compact {
                                self.draft.compact = values.compact;
                            }
                            if !self.edited_before_load.terminal_priority {
                                self.draft.terminal_priority = values.terminal_priority;
                            }
                            if !self.edited_before_load.board_hidden {
                                self.draft.board_hidden = values.board_hidden;
                            }
                            if !self.edited_before_load.drag_select {
                                self.draft.drag_select = values.drag_select;
                            }
                            if !self.edited_before_load.copy_on_select {
                                self.draft.copy_on_select = values.copy_on_select;
                            }
                            if !self.edited_before_load.agent_groups {
                                self.draft.agent_groups = values.agent_groups;
                            }
                            if !self.edited_before_load.scroll_speed {
                                self.draft.feel.scroll_speed = values.feel.scroll_speed;
                            }
                            if !self.edited_before_load.text_scale {
                                self.draft.text_scale = values.text_scale;
                            }
                            let look = &self.edited_before_load.look;
                            look.merge(&mut self.draft.look, &values.look);
                            applied = true;
                        }
                        Err(error) => {
                            self.blocked = true;
                            self.error = Some(error.to_string());
                        }
                    }
                }
                Completion::Saved(revision, result) => self.complete(revision, result),
                Completion::KeyRowsLoaded(result) => self.key_rows.loaded(result),
                Completion::KeyRowsSaved(revision, result) => {
                    self.key_rows.completed(revision, result)
                }
            }
        }
        self.flush();
        #[cfg(any(target_os = "ios", test))]
        if self.in_flight.is_none()
            && (self.ready() || self.blocked || self.write_failed)
            && self.key_rows.idle()
        {
            self.background.take();
        }
        applied
    }

    fn complete(&mut self, revision: u64, result: Result<()>) {
        if self.in_flight != Some(revision) {
            return;
        }
        self.in_flight = None;
        match result {
            Ok(()) => {
                self.saved = revision;
                self.error = None;
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.write_failed = !self.retry_requested;
            }
        }
    }

    pub fn flush(&mut self) {
        self.key_rows.flush(&self.sender);
        if !self.loaded
            || self.blocked
            || self.write_failed
            || self.in_flight.is_some()
            || self.saved == self.revision
        {
            return;
        }
        match self.sender.try_send(Request::Save {
            revision: self.revision,
            values: Box::new(self.draft.clone()),
        }) {
            Ok(()) => {
                self.in_flight = Some(self.revision);
                self.retry_requested = false;
            }
            Err(mpsc::TrySendError::Full(_)) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.error = Some("settings worker disconnected".into());
                self.blocked = true;
            }
        }
    }

    pub fn lifecycle(&mut self, phase: gpui::AppLifecyclePhase) {
        if matches!(
            phase,
            gpui::AppLifecyclePhase::Inactive
                | gpui::AppLifecyclePhase::Background
                | gpui::AppLifecyclePhase::Disconnected
        ) {
            #[cfg(any(target_os = "ios", test))]
            if (!self.ready() && !self.blocked || !self.key_rows.idle())
                && self.background.is_none()
            {
                self.background = BackgroundTask::begin("Saving yebisu settings");
            }
            self.flush();
        }
        if phase == gpui::AppLifecyclePhase::Active {
            self.retry();
        }
    }

    pub fn retry(&mut self) {
        self.key_rows.retry();
        self.write_failed = false;
        self.retry_requested = true;
        self.flush();
    }

    /// The worker answered the first load (values, or an error kept as such).
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    pub fn ready(&self) -> bool {
        self.loaded && !self.blocked && self.saved == self.revision
    }

    /// The sheet's state line (D7): "Saved" only after the worker reported
    /// the write of the current draft; a failure keeps the draft and offers
    /// Retry unless the store itself could not be read.
    pub(crate) fn save_status(&self) -> SaveStatus {
        match &self.error {
            Some(reason) => SaveStatus::Failed {
                reason: reason.clone(),
                retry: !self.blocked,
            },
            None => match self.key_rows.save_status() {
                Some(status) => status,
                None if self.ready() => SaveStatus::Saved,
                None => SaveStatus::Saving,
            },
        }
    }

    #[allow(dead_code, reason = "P11 confirmation UI consumes this foundation")]
    pub fn confirm_regeneration(&mut self) {
        self.regeneration_confirmed = true;
    }
    #[allow(
        dead_code,
        reason = "P11 key worker must consume explicit confirmation once"
    )]
    pub fn take_regeneration_confirmation(&mut self) -> bool {
        std::mem::take(&mut self.regeneration_confirmed)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod retry_tests;

#[cfg(test)]
mod selection_tests;

#[cfg(test)]
mod font_tests;

#[cfg(test)]
mod font_faces_tests;

#[cfg(test)]
mod family_tests;

#[cfg(test)]
mod face_tests;

#[cfg(test)]
mod together_tests;

#[cfg(test)]
mod notification_tests;

#[cfg(test)]
mod theme_tests;

#[cfg(test)]
mod size_tests;

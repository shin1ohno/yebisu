//! Appearance controls and the single explicit dispatch route.
use super::{editor::IoState, publication::Fence, settings_root};
use crate::{
    app::Smoke,
    host_settings::{
        authority::{Selection, owner},
        service::Service,
    },
    input_port::{InputField, field::Look, world::field},
    settings_pages::Page,
    settings_sheet::button,
    shell::style::{color, metric, radius},
};
use gpui::{AnyElement, AppLifecyclePhase, Context, Window, div, prelude::*, px, rgb};
use std::time::Instant;
use yebisu_input::{Field, FieldEvent};

const PATH_PLACEHOLDER: &str = "Absolute file path";
const PATH_BYTES: usize = 4096;

impl Smoke {
    pub(crate) fn open_host_entry(&mut self, cx: &mut Context<Self>) {
        self.retire_host_entry();
        let target = self.terminal.reconnect.target.clone();
        let Some(root) = settings_root() else {
            return;
        };
        if target.is_empty() {
            return;
        }
        self.host_entry_generation = self.terminal.link.generation;
        self.host_entry_connected = self.terminal.live.connected;
        self.host_entry_invalid = false;
        if self.host_entry.open(root, target).is_err() {
            self.host_entry.note_failure();
        }
        // After another host or connection the field can still be there.
        let path = self.host_entry_path().to_owned();
        self.set_field_text(field::SETTINGS_PATH, &path, cx);
        cx.notify();
    }

    /// The path's draft is there to edit.
    pub(crate) fn host_entry_open(&self) -> bool {
        self.host_entry.draft.is_some()
    }

    /// The Settings file path field for the input core, while its draft is
    /// for this host and connection.
    pub(crate) fn host_entry_input(&self) -> Option<Field> {
        self.host_entry_current()
            .then(|| Field::line(field::SETTINGS_PATH, PATH_BYTES))
    }

    pub(crate) fn host_entry_path(&self) -> &str {
        self.host_entry
            .draft
            .as_ref()
            .map_or("", |draft| &draft.path)
    }

    /// Whether a composition is open in the path; nothing is saved or read
    /// from half of one.
    pub(super) fn host_entry_marked(&self) -> bool {
        self.field_is_composing(field::SETTINGS_PATH)
    }

    /// What a key did in the path field.
    pub(crate) fn host_entry_event(&mut self, event: FieldEvent, window: &Window) {
        if !self.host_entry_current() {
            return;
        }
        match event {
            FieldEvent::Changed => {
                let path = self.field_text(field::SETTINGS_PATH).unwrap_or_default();
                if path != self.host_entry_path() {
                    let path = path.to_owned();
                    self.invalidate_host_entry();
                    self.host_entry_invalid = self.host_entry.edit_path(path).is_err();
                }
            }
            // The field keeps the cursor, so Escape does not close Settings.
            FieldEvent::Submit(_) | FieldEvent::Cancel => self.lower_keyboard(window),
            FieldEvent::Up | FieldEvent::Down | FieldEvent::Paste => {}
        }
    }

    /// The field refused a text (a line break, or too long): what it still
    /// shows is not what the person meant to save or read.
    pub(crate) fn refuse_host_entry_input(&mut self) {
        if self.host_entry_current() {
            self.invalidate_host_entry();
            let _ = self.host_entry.reject_input();
            self.host_entry_invalid = true;
        }
    }

    /// The draft is for the host and the page that are shown. Whether the
    /// host can be read now is no part of it: the person goes on typing the
    /// path while the app is away or the connection is lost.
    pub(super) fn host_entry_current(&self) -> bool {
        self.settings_modal
            && self.settings_page == Page::Appearance
            && self.host_entry.draft.as_ref().is_some_and(|draft| {
                draft.identity.target == self.terminal.reconnect.target
                    && draft.token.as_ref().is_none_or(|token| {
                        crate::hosts::settings_file_guard::current_epoch() == Some(token.epoch)
                    })
            })
    }

    pub(crate) fn reconcile_host_entry(&mut self, cx: &mut Context<Self>) {
        if self.setup.loaded
            && let Some(root) = settings_root()
        {
            self.host_entry
                .reconcile_saved_hosts(&root, &self.setup.hosts);
        }
        let should_open = self.settings_modal && self.settings_page == Page::Appearance;
        if self.host_entry_open() && !self.host_entry_current() {
            self.retire_host_entry();
        }
        let connection = (self.terminal.link.generation, self.terminal.live.connected);
        if self.host_entry_open()
            && (self.host_entry_generation, self.host_entry_connected) != connection
        {
            self.reload_host_entry(cx);
        }
        if should_open && !self.host_entry_open() && !self.terminal.reconnect.target.is_empty() {
            self.open_host_entry(cx);
        }
    }

    /// The app is away: what was read is hidden and nothing is read. Back
    /// again the file is read anew.
    pub(crate) fn host_entry_lifecycle(
        &mut self,
        phase: AppLifecyclePhase,
        cx: &mut Context<Self>,
    ) {
        let away = !matches!(
            phase,
            AppLifecyclePhase::Active | AppLifecyclePhase::Foreground
        );
        let was = std::mem::replace(&mut self.host_entry_suspended, away);
        if away {
            self.invalidate_host_entry();
        } else if was && self.host_entry_open() {
            self.reload_host_entry(cx);
        }
    }

    /// Reads the saved path and the file again. A path that the person began
    /// to change stays as it is.
    fn reload_host_entry(&mut self, cx: &mut Context<Self>) {
        let edited = self.host_entry.draft.as_ref().is_some_and(|d| d.dirty);
        if edited || self.host_entry_marked() {
            self.invalidate_host_entry();
            self.host_entry_generation = self.terminal.link.generation;
            self.host_entry_connected = self.terminal.live.connected;
        } else {
            self.open_host_entry(cx);
        }
    }

    pub(crate) fn invalidate_host_entry(&mut self) {
        self.host_entry_fence = None;
        self.host_entry_diagnostic = None;
        owner().deselect();
        Service::global().cancel();
    }

    pub(crate) fn retire_host_entry(&mut self) {
        self.invalidate_host_entry();
        self.host_entry.retire();
    }

    pub(crate) fn poll_host_entry(&mut self, cx: &mut Context<Self>) {
        if self.host_entry.poll().is_err() {
            self.host_entry.note_failure();
        }
        if self.host_entry_current() {
            if let Some(draft) = &self.host_entry.draft
                && !draft.dirty
                && !self.host_entry_marked()
            {
                let path = draft.path.clone();
                self.set_field_text(field::SETTINGS_PATH, &path, cx);
            }
            if let Some(identity) = self.host_entry.ready_read.take() {
                self.dispatch_host_entry_read(identity);
            }
            cx.notify();
        }
    }

    fn dispatch_host_entry_read(&mut self, identity: super::worker::Identity) {
        self.invalidate_host_entry();
        if !self.host_entry_current()
            || self.host_entry_suspended
            || !self.terminal.live.connected
            || self.host_entry_marked()
            || self.host_entry_invalid
            || !self.host_entry.is_current_approved(&identity)
        {
            return;
        }
        let Some(draft) = self.host_entry.draft.as_ref() else {
            return;
        };
        let selection = Selection {
            host: identity.target.clone(),
            path: Some(draft.path.clone()),
            reader_approved: true,
        };
        if owner().select(selection).is_err() {
            return;
        }
        let Some(count) = self.host_entry_read_count.checked_add(1) else {
            return;
        };
        self.host_entry_read_count = count;
        Service::global().begin(self.terminal.link.generation, Instant::now());
        let status = Service::global().status(Instant::now());
        self.host_entry_diagnostic = status.unavailable.clone();
        self.host_entry_fence = Fence::capture(
            identity,
            &self.host_entry,
            self.terminal.link.generation,
            &status,
        );
    }

    fn host_entry_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = Look {
            // The caret stands alone in the empty field.
            placeholder: if self.field_has_cursor(field::SETTINGS_PATH) {
                ""
            } else {
                PATH_PLACEHOLDER
            },
            ..Look::default()
        };
        InputField::new(field::SETTINGS_PATH, "host-settings-path", look)
            .render(cx)
            .relative()
            .h(px(44.))
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(color::RAISED))
            .bg(rgb(color::BACKGROUND))
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SETTINGS_HOST_FILE_PATH,
                "Settings file path",
            ))
            .into_any_element()
    }

    pub(super) fn render_host_entry(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(draft) = self.host_entry.draft.as_ref() else {
            return div().child("No saved host selected").into_any_element();
        };
        if self.field_text(field::SETTINGS_PATH).is_none() {
            return div()
                .child("Settings file entry unavailable")
                .into_any_element();
        }
        let ready = !self.host_entry_marked()
            && !self.host_entry_invalid
            && !matches!(draft.state, IoState::Loading | IoState::Saving)
            && draft.token.as_ref().is_some_and(|token| {
                crate::hosts::settings_file_guard::current_epoch() == Some(token.epoch)
            });
        let valid = crate::host_settings::ConfigPath::new(&draft.path).is_ok();
        let denied = self.host_entry.is_denied();
        let label = if draft.approved {
            "Save & Read"
        } else {
            "Save path"
        };
        let state = match draft.state {
            IoState::Loading => "Loading",
            IoState::Unsaved => "Unsaved changes",
            IoState::Saving => "Saving",
            IoState::Saved => "Saved",
            IoState::NotSaved => "Not saved",
        };
        let can_save = ready && valid && !denied;
        let can_read = ready && !denied && self.host_entry.is_current_approved(&draft.identity);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child("Settings file path")
            .child(self.host_entry_field(cx))
            .children(
                (self.host_entry_invalid || (!draft.path.is_empty() && !valid))
                    .then_some("Invalid file path"),
            )
            .child(
                button(
                    "host-settings-approval",
                    if draft.approved {
                        "Reader approval: ON"
                    } else {
                        "Reader approval: OFF"
                    },
                    !denied && (draft.approved || ready),
                )
                .children(crate::qa_ax::mark(
                    crate::qa_ax::ids::SETTINGS_HOST_FILE_APPROVAL,
                    if draft.approved {
                        "Reader approval: ON"
                    } else {
                        "Reader approval: OFF"
                    },
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.host_entry_current() || this.host_entry.is_denied() {
                        return;
                    }
                    let approved = this
                        .host_entry
                        .draft
                        .as_ref()
                        .is_some_and(|draft| draft.approved);
                    if !approved && this.host_entry_marked() {
                        return;
                    }
                    this.invalidate_host_entry();
                    if this.host_entry.approve(!approved).is_err() {
                        this.host_entry.note_failure();
                    }
                    cx.notify();
                })),
            )
            .child(
                button("host-settings-save", label, can_save)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::SETTINGS_HOST_FILE_SAVE,
                        label,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !can_save || !this.host_entry_current() || this.host_entry_marked() {
                            return;
                        }
                        this.invalidate_host_entry();
                        let read = this
                            .host_entry
                            .draft
                            .as_ref()
                            .is_some_and(|draft| draft.approved);
                        if this.host_entry.save(read).is_err() {
                            this.host_entry.note_failure();
                        }
                        cx.notify();
                    })),
            )
            .child(
                button("host-settings-read-again", "Read again", can_read)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::SETTINGS_HOST_FILE_READ,
                        "Read again",
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !can_read || !this.host_entry_current() || this.host_entry_marked() {
                            return;
                        }
                        this.invalidate_host_entry();
                        if this.host_entry.read_again().is_err() {
                            this.host_entry.note_failure();
                        }
                        cx.notify();
                    })),
            )
            .children(denied.then(|| {
                button("host-settings-retry", "Retry saving OFF", true).on_click(cx.listener(
                    |this, _, _, cx| {
                        if this.host_entry.retry_revoke().is_err() {
                            this.host_entry.note_failure();
                        }
                        cx.notify();
                    },
                ))
            }))
            .child(
                div()
                    .child(format!("Path: {state}"))
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::SETTINGS_HOST_FILE_STATE,
                        "Path save state",
                    )),
            )
            .into_any_element()
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "field_tests.rs"]
mod tests;

//! Appearance controls and the single explicit dispatch route.
use super::{
    editor::IoState,
    field::{FieldEvent, PathField},
    publication::Fence,
    settings_root,
};
use crate::{
    app::Smoke,
    host_settings::{
        authority::{Selection, owner},
        display::Display,
        service::Service,
    },
    settings_pages::Page,
    settings_sheet::button,
};
use gpui::{AnyElement, Context, KeyDownEvent, Window, div, prelude::*};
use std::time::{Duration, Instant};

/// How long an unsubmitted revocation waits before it is tried again.
const REVOCATION_RETRY: Duration = Duration::from_secs(1);

/// What the page shows, as `render_host_entry` and `render_p15_settings`
/// draw it.
#[derive(PartialEq)]
pub(crate) struct Shown {
    path: String,
    approved: bool,
    state: IoState,
    has_token: bool,
    can_read: bool,
    denied: bool,
    file: Display,
}

impl Smoke {
    pub(crate) fn open_host_entry(&mut self, cx: &mut Context<Self>) {
        self.retire_host_entry(cx);
        let target = self.terminal.reconnect.target.clone();
        let Some(root) = settings_root() else {
            return;
        };
        if target.is_empty() || self.host_entry_suspended {
            return;
        }
        self.host_entry_generation = self.terminal.link.generation;
        self.host_entry_connected = self.terminal.live.connected;
        self.host_entry_invalid = false;
        self.host_entry_marked = false;
        if self.host_entry.open(root, target).is_err() {
            self.host_entry.note_failure();
        }
        let owner = cx.entity().downgrade();
        let field = cx.new(|cx| PathField::new(Some(owner), cx));
        let events = cx.subscribe(&field, |this, source, event, cx| {
            let current = this
                .host_entry_field
                .as_ref()
                .is_some_and(|field| field.entity_id() == source.entity_id());
            if !current || !this.host_entry_current() {
                return;
            }
            match event {
                FieldEvent::Changed(path, marked) => {
                    this.host_entry_marked = *marked;
                    let changed = this
                        .host_entry
                        .draft
                        .as_ref()
                        .is_some_and(|draft| draft.path != *path);
                    if changed {
                        this.invalidate_host_entry();
                        this.host_entry_invalid = this.host_entry.edit_path(path.clone()).is_err();
                    }
                }
                FieldEvent::Invalid => {
                    this.invalidate_host_entry();
                    let _ = this.host_entry.reject_input();
                    this.host_entry_invalid = true;
                }
            }
            cx.notify();
        });
        self.host_entry_focus = Some(field.read(cx).focus_handle());
        self.host_entry_field = Some(field);
        self.host_entry_subscription = Some(events);
        cx.notify();
    }

    pub(super) fn host_entry_current(&self) -> bool {
        self.settings_modal
            && self.settings_page == Page::Appearance
            && !self.host_entry_suspended
            && self.host_entry_generation == self.terminal.link.generation
            && self.host_entry_connected == self.terminal.live.connected
            && self.host_entry.draft.as_ref().is_some_and(|draft| {
                draft.identity.target == self.terminal.reconnect.target
                    && draft.token.as_ref().is_none_or(|token| {
                        crate::hosts::settings_file_guard::current_epoch() == Some(token.epoch)
                    })
            })
    }

    pub(crate) fn host_entry_accepts_key(&self, event: &KeyDownEvent, window: &Window) -> bool {
        let modifiers = event.keystroke.modifiers;
        self.host_entry_current()
            && self
                .host_entry_focus
                .as_ref()
                .is_some_and(|focus| focus.is_focused(window))
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && event
                .keystroke
                .key_char
                .as_ref()
                .is_some_and(|text| !text.is_empty() && text.chars().all(|ch| !ch.is_control()))
    }

    pub(crate) fn reconcile_host_entry(&mut self, cx: &mut Context<Self>) {
        if self.setup.loaded
            && let Some(root) = settings_root()
        {
            self.host_entry
                .reconcile_saved_hosts(&root, &self.setup.hosts);
        }
        let should_open = self.settings_modal
            && self.settings_page == Page::Appearance
            && !self.host_entry_suspended;
        if self.host_entry_field.is_some() && !self.host_entry_current() {
            self.retire_host_entry(cx);
        }
        if should_open
            && self.host_entry_field.is_none()
            && !self.terminal.reconnect.target.is_empty()
        {
            self.open_host_entry(cx);
        }
    }

    pub(crate) fn invalidate_host_entry(&mut self) {
        self.host_entry_fence = None;
        self.host_entry_diagnostic = None;
        owner().deselect();
        Service::global().cancel();
    }

    pub(crate) fn retire_host_entry(&mut self, cx: &mut Context<Self>) {
        self.invalidate_host_entry();
        if let Some(field) = self.host_entry_field.take() {
            field.update(cx, |field, cx| field.retire(cx));
        }
        self.host_entry_subscription = None;
        self.host_entry_focus = None;
        self.host_entry_marked = false;
        self.host_entry.retire();
    }

    pub(crate) fn poll_host_entry(&mut self, cx: &mut Context<Self>) {
        if self.host_entry.poll().is_err() {
            self.host_entry.note_failure();
        }
        if self.host_entry_current() {
            if let (Some(field), Some(draft)) = (&self.host_entry_field, &self.host_entry.draft)
                && !draft.dirty
                && !self.host_entry_marked
                && field.read(cx).text() != draft.path
            {
                let path = draft.path.clone();
                field.update(cx, |field, cx| field.set_text(path, cx));
            }
            if let Some(identity) = self.host_entry.ready_read.take() {
                self.dispatch_host_entry_read(identity);
            }
        }
        // A frame only for a page that would show something else: the loop
        // runs again after every notify, so one each pass would never rest.
        let shown = self.host_entry_shown_now();
        if self.host_entry_shown != shown {
            self.host_entry_shown = shown;
            cx.notify();
        }
    }

    /// What the open page shows of the entry and of the file's read; None
    /// while it is closed or belongs to another connection.
    fn host_entry_shown_now(&self) -> Option<Shown> {
        if !self.host_entry_current() {
            return None;
        }
        let draft = self.host_entry.draft.as_ref()?;
        Some(Shown {
            path: draft.path.clone(),
            approved: draft.approved,
            state: draft.state,
            has_token: draft.token.is_some(),
            can_read: self.host_entry.is_current_approved(&draft.identity),
            denied: self.host_entry.is_denied(),
            file: self.host_settings_status().1,
        })
    }

    /// When `poll_host_entry` has something to do that nothing raises.
    pub(crate) fn host_entry_deadline(&self, now: Instant) -> Option<Instant> {
        let read = self
            .host_entry_current()
            .then(|| Service::global().deadline())
            .flatten();
        let revocation = self
            .host_entry
            .revocation_waits()
            .then(|| now + REVOCATION_RETRY);
        read.into_iter().chain(revocation).min()
    }

    fn dispatch_host_entry_read(&mut self, identity: super::worker::Identity) {
        self.invalidate_host_entry();
        if !self.host_entry_current()
            || !self.terminal.live.connected
            || self.host_entry_marked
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

    pub(super) fn render_host_entry(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(draft) = self.host_entry.draft.as_ref() else {
            return div().child("No saved host selected").into_any_element();
        };
        let Some(field) = self.host_entry_field.as_ref() else {
            return div()
                .child("Settings file entry unavailable")
                .into_any_element();
        };
        let marked = self.host_entry_marked || field.read(cx).marked();
        let ready = !marked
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
            .child(field.clone())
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
                    if !approved && this.host_entry_marked {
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
                        if !can_save || !this.host_entry_current() || this.host_entry_marked {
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
                        if !can_read || !this.host_entry_current() || this.host_entry_marked {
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

//! The text fields of the Add host and Edit host sheets beside Host: SSH
//! options, the ET destination and Name. This says when each is there and
//! takes text, how it looks and what its keys do; the input core edits them
//! (`input_port`).
//!
//! A field keeps the cursor while a setup job runs and takes no text until
//! the reply (`Field::enabled`). So the reply makes no text input come or
//! go: on an iPad UIKit crashed when herdr-uikit gave its text view up and
//! took it back at once (YT-13, docs/ssh-options.md).
use super::options_et::Transport;
use crate::{
    app::Smoke,
    et::destination::MAX_DESTINATION_BYTES,
    hosts::{MAX_HOST_NAME_BYTES, ssh_options::MAX_OPTIONS_BYTES},
    input_port::{InputField, field::Look, world::field},
    shell::{
        add_host::SheetMode,
        style::{color, metric, radius},
    },
};
use gpui::{Context, Div, Stateful, Window, prelude::*, px, rgb};
use yebisu_input::{Field, FieldEvent, FieldId};

pub(super) const NAME_PLACEHOLDER: &str = "Optional";
pub(super) const OPTIONS_PLACEHOLDER: &str = "-J user@jump";
pub(super) const ET_PLACEHOLDER: &str = "host.tailnet-name.ts.net";

/// The Name field's text and where it came from: a name the person typed is
/// kept, one a nearby device suggested is saved for that device only.
#[derive(Debug, Default)]
pub(super) struct NameEdit {
    text: String,
    manual: bool,
    suggested_for: Option<String>,
    edited: bool,
}

impl NameEdit {
    pub(super) fn new(saved: Option<String>) -> Self {
        Self {
            manual: saved.is_some(),
            text: saved.unwrap_or_default(),
            ..Self::default()
        }
    }

    /// The person changed the field to `text`.
    fn typed(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.edited = true;
        self.manual = true;
    }

    /// Whether `name` of the device at `address` went in.
    fn suggest(&mut self, address: &str, name: String) -> bool {
        if self.manual {
            return false;
        }
        self.text = name;
        self.suggested_for = Some(address.to_owned());
        self.edited = true;
        true
    }

    pub(super) fn name_to_save(&self, target: &str) -> Option<String> {
        let address = target
            .split_once('@')
            .map_or(target, |(_, address)| address);
        (self.edited && (self.manual || self.suggested_for.as_deref() == Some(address)))
            .then(|| self.text.trim().to_owned())
    }
}

impl Smoke {
    /// The fields under Host, from the top, for the input core.
    pub(crate) fn host_fields(&self) -> Vec<Field> {
        let sheet = &self.shell.hosts_sheet;
        let Some(session) = &sheet.add else {
            return Vec::new();
        };
        let idle = !self.setup.busy;
        let field = |id, limit, enabled| Field {
            enabled,
            ..Field::line(id, limit)
        };
        // SSH options and the destination take more than their parsers read,
        // so a text that is too long shows its reason.
        let options = (session.mode != SheetMode::Open).then(|| {
            let enabled = session.flow.can_edit_host() && idle;
            field(field::HOST_OPTIONS, 2 * MAX_OPTIONS_BYTES, enabled)
        });
        let et = (sheet.et.host.is_some() && sheet.et.chosen == Transport::Et)
            .then(|| field(field::HOST_ET, 2 * MAX_DESTINATION_BYTES, self.et_idle()));
        let name = (session.mode != SheetMode::Open)
            .then(|| field(field::HOST_NAME, MAX_HOST_NAME_BYTES, idle));
        [options, et, name].into_iter().flatten().collect()
    }

    /// The text one of `host_fields` opens with.
    pub(crate) fn host_field_opens(&self, id: FieldId) -> &str {
        let sheet = &self.shell.hosts_sheet;
        match id {
            field::HOST_OPTIONS => sheet
                .add
                .as_ref()
                .map_or("", |session| &session.flow.options_text),
            field::HOST_ET => &sheet.et.typed,
            _ => &sheet.name.text,
        }
    }

    /// A key or a text in one of `host_fields`. The sheet reads SSH options
    /// with every frame (`hosts_sync_options`).
    pub(crate) fn host_field_event(&mut self, id: FieldId, event: FieldEvent, window: &Window) {
        match event {
            FieldEvent::Changed => {
                let text = self.field_text(id).unwrap_or_default().to_owned();
                let sheet = &mut self.shell.hosts_sheet;
                match id {
                    field::HOST_ET => sheet.et.typed = text,
                    field::HOST_NAME => sheet.name.typed(&text),
                    _ => {}
                }
            }
            FieldEvent::Submit(_) | FieldEvent::Cancel => self.lower_keyboard(window),
            FieldEvent::Up | FieldEvent::Down | FieldEvent::Paste => {}
        }
    }

    /// The name of a nearby device the person picked.
    pub(super) fn suggest_host_name(
        &mut self,
        address: &str,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if self.shell.hosts_sheet.name.suggest(address, name.clone()) {
            self.set_field_text(field::HOST_NAME, &name, cx);
        }
    }

    /// Shows the texts of a sheet that opened: one that was open already,
    /// for another host, still has its fields.
    pub(super) fn refill_host_fields(&mut self, cx: &mut Context<Self>) {
        for id in [field::HOST_OPTIONS, field::HOST_ET, field::HOST_NAME] {
            let text = self.host_field_opens(id).to_owned();
            self.set_field_text(id, &text, cx);
        }
    }

    /// One of the sheet's fields, Host included. The accent border shows
    /// that it takes text; else its edge is lighter than the read-only key
    /// block's.
    pub(super) fn sheet_field(
        &self,
        id: FieldId,
        name: &'static str,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let border = if self.field_takes_text(id) {
            color::ACCENT
        } else {
            color::SLATE
        };
        let look = Look {
            placeholder,
            ..Look::default()
        };
        InputField::new(id, name, look)
            .render(cx)
            .relative()
            .h(px(super::view::HOST_CONTROL_HEIGHT))
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(color::BACKGROUND))
    }
}

#[cfg(test)]
#[path = "fields_tests.rs"]
mod tests;

//! U1: the SSH options part of the Add host and Edit host sheets (plan
//! 3.9): the field under Host with its live summary and notes, the jump
//! lines it needs, the routed fingerprint card's text and "I compared…",
//! and the `qa.state` fields (C1.8). The rules live in `AddHostFlow`,
//! `options_summary` and `jump_rows`; this file only connects and draws them.
use super::{
    jump_rows::{self, JumpLines},
    options_field::OptionsField,
    options_summary::{self, Summary},
    view::button,
};
use crate::{
    app::Smoke,
    shell::add_host::{AddHostFlow, AddHostStep, SheetMode},
    shell::style::{color, metric},
};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};
use serde_json::{Value, json};

/// The card's first line for a key seen through jumps, or directly.
pub(crate) fn fingerprint_intro(flow: &AddHostFlow) -> String {
    match flow.last_jump() {
        Some(jump) => format!(
            "Seen through {jump}. Compare it on {} itself (`ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`)",
            flow.typed_host.trim()
        ),
        None => "Compare this with the host before you trust it:".into(),
    }
}

/// The confirmation's label.
pub(crate) fn compared_label(flow: &AddHostFlow) -> String {
    format!(
        "I compared this fingerprint on {} itself",
        flow.typed_host.trim()
    )
}

/// The C1.8 fields of the open sheet; all null with none open.
pub(crate) fn qa_fields(open: Option<(&AddHostFlow, &Summary)>) -> [(&'static str, Value); 5] {
    let Some((flow, summary)) = open else {
        return [
            ("options", Value::Null),
            ("jumps", Value::Null),
            ("alias", Value::Null),
            ("step", Value::Null),
            ("compared", Value::Null),
        ];
    };
    let step = match flow.step {
        AddHostStep::Address => "address",
        AddHostStep::Trust => "trust",
        AddHostStep::SignIn => "sign-in",
    };
    [
        ("options", json!(flow.options.qa_code())),
        ("jumps", json!(summary.chain.len())),
        ("alias", json!(if summary.alias() { "set" } else { "none" })),
        ("step", json!(step)),
        ("compared", json!(flow.compared)),
    ]
}

impl Smoke {
    /// Publishes the C1.8 fields; with no sheet open they are null.
    pub(super) fn report_options_qa(&self, open: Option<(&AddHostFlow, &Summary)>) {
        for (key, value) in qa_fields(open) {
            crate::qa_ax::report(key, || value);
        }
    }

    /// The field's first text when a sheet opens: Edit shows the saved
    /// options as `render` writes them; Add starts empty.
    pub(super) fn hosts_open_options(&mut self, mode: SheetMode, host: &str) {
        let text = match mode {
            SheetMode::Edit => options_summary::saved_text(&self.setup, host),
            SheetMode::Add | SheetMode::Open => String::new(),
        };
        let saved = options_summary::saved_hosts(&self.setup);
        if let Some(session) = self.shell.hosts_sheet.add.as_mut() {
            let summary = options_summary::summarize(&saved, &session.flow.typed_host, &text);
            session.flow.sync_options(&text, summary.options);
        }
    }

    /// Feeds the field into the flow and returns the summary of the
    /// options the flow holds. A refused edit puts the flow's text back.
    pub(super) fn hosts_sync_options(&mut self, cx: &mut Context<Self>) -> Option<Summary> {
        let saved = options_summary::saved_hosts(&self.setup);
        let field = self.shell.hosts_sheet.options.clone();
        let session = self.shell.hosts_sheet.add.as_mut()?;
        if let Some(field) = field {
            let text = field.read(cx).text().to_owned();
            let summary = options_summary::summarize(&saved, &session.flow.typed_host, &text);
            if !session.flow.sync_options(&text, summary.options)
                && session.flow.options_text != text
            {
                let kept = session.flow.options_text.clone();
                field.update(cx, |field, _| field.set_text(kept));
            }
        }
        let flow = &session.flow;
        Some(options_summary::summarize(
            &saved,
            &flow.typed_host,
            &flow.options_text,
        ))
    }

    /// The rows of the jump lines the typed route needs.
    pub(super) fn hosts_jump_lines(&self, flow: &AddHostFlow) -> JumpLines {
        let Some(options) = flow.options.valid() else {
            return JumpLines::default();
        };
        let saved = options_summary::saved_hosts(&self.setup);
        jump_rows::jump_lines(&saved, &flow.typed_host, options)
    }

    /// The SSH options label, field, summary and notes.
    pub(super) fn options_block(
        &mut self,
        flow: &AddHostFlow,
        summary: &Summary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = flow.options_text.clone();
        let field = self
            .shell
            .hosts_sheet
            .options
            .get_or_insert_with(|| cx.new(|cx| OptionsField::new(text, cx)))
            .clone();
        let enabled = flow.can_edit_host() && !self.setup.busy;
        field.update(cx, |field, _| field.set_enabled(enabled));
        let refused = flow.options.valid().is_none();
        let saved = options_summary::saved_hosts(&self.setup);
        let pin_note = flow
            .options
            .valid()
            .and_then(|options| jump_rows::pin_note(&saved, &flow.typed_host, options));
        let notes = jump_rows::also_note(&summary.also)
            .into_iter()
            .chain(pin_note)
            .map(|note| div().text_color(rgb(color::MUTED)).child(note));
        div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .child(div().text_color(rgb(color::MUTED)).child("SSH options"))
            .child(field)
            .child(
                div()
                    .id("options-summary")
                    .debug_selector(|| "options-summary".into())
                    .relative()
                    .text_color(rgb(if refused { color::RED } else { color::TEXT }))
                    .child(summary.text.clone())
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::HOSTS_OPTIONS_SUMMARY,
                        summary.text.clone(),
                    )),
            )
            .children(notes)
            .into_any_element()
    }

    /// The other hosts the key on the card will be trusted for, with the
    /// options that Trust saves.
    pub(super) fn trust_note(&self) -> Option<String> {
        let session = self.shell.hosts_sheet.add.as_ref()?;
        let host = session.flow.typed_host.trim();
        let saved = options_summary::saved_hosts(&self.setup);
        let options = session.pending()?.options(&saved, host);
        jump_rows::trust_note(&saved, host, &options)
    }

    /// "I compared this fingerprint on {target} itself", for a key seen
    /// through jumps; Trust waits for it.
    pub(super) fn compared_toggle(
        &self,
        flow: &AddHostFlow,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if flow.step != AddHostStep::Trust || !flow.routed() {
            return None;
        }
        let compared = flow.compared;
        let label = compared_label(flow);
        // On is drawn as a primary button; its accessible value says which.
        Some(
            button("host-compared", label.clone(), !flow.scanning, compared)
                .aria_label(format!("{label}: {}", if compared { "on" } else { "off" }))
                .relative()
                .justify_start()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(session) = this.shell.hosts_sheet.add.as_mut()
                        && session.flow.set_compared(!compared)
                    {
                        cx.notify();
                    }
                }))
                .children(crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_COMPARED, label))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "options_view_tests.rs"]
mod tests;

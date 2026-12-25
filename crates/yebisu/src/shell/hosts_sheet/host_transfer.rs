//! The Hosts list's Copy list and Paste list: they carry the saved hosts to
//! another iPad over the clipboard, which iPadOS shares between a person's
//! devices (`hosts/transfer.rs`). A host that came this way has no trusted
//! key, so its first Open leads to the Edit sheet's Scan.
use super::view::button;
use crate::{
    app::Smoke,
    handoff::Payload,
    hosts::transfer,
    setup::Job,
    shell::{
        add_host::{AddHostSession, SheetMode},
        style::metric,
    },
};
use gpui::{AnyElement, ClipboardItem, Context, div, prelude::*, px};

impl Smoke {
    pub(super) fn host_transfer_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.setup.busy;
        div()
            .flex()
            .flex_wrap()
            .gap(px(metric::INLINE_GAP))
            .when(!self.setup.hosts.is_empty(), |row| {
                row.child(
                    button("hosts-copy-list", "Copy list", !busy, false)
                        .on_click(cx.listener(|this, _, _, cx| this.copy_host_list(cx))),
                )
            })
            .child(
                button("hosts-paste-list", "Paste list", !busy, false)
                    .on_click(cx.listener(|this, _, _, cx| this.paste_host_list(cx))),
            )
            .into_any_element()
    }

    fn copy_host_list(&mut self, cx: &mut Context<Self>) {
        if self.setup.busy {
            return;
        }
        let list = transfer::export(&self.setup.saved());
        cx.write_to_clipboard(ClipboardItem::new_string(list));
        self.setup.status =
            "Copied addresses, names and SSH options, no keys. Tap Paste list on your other iPad."
                .into();
        cx.notify();
    }

    fn paste_host_list(&mut self, cx: &mut Context<Self>) {
        if self.setup.busy {
            return;
        }
        match crate::handoff_clipboard::read(false, cx) {
            Ok(Payload::Text(text)) if text.len() <= transfer::MAX_BYTES => {
                self.start_job(Job::Import(text), cx);
            }
            Ok(_) | Err(_) => {
                self.setup.status = "The clipboard has no yebisu host list.".into();
                cx.notify();
            }
        }
    }

    /// In place of Retry when a saved host's key is not trusted: the Edit
    /// sheet scans it, and the person compares the fingerprint there.
    pub(super) fn check_key_button(
        &self,
        session: &AddHostSession,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !session.key_refused || session.mode != SheetMode::Open {
            return None;
        }
        let host = session.saved.clone();
        Some(
            button(
                "host-check-key",
                "Check the host key",
                !self.setup.busy,
                true,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.hosts_open_add(SheetMode::Edit, &host, cx);
            }))
            .into_any_element(),
        )
    }
}

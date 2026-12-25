//! Every way out of the key editor that does not save. A key that was changed
//! is asked about once, in a band under the sheet's title, which is on the
//! screen wherever the page is scrolled. The same way again, or Discard, then
//! goes on; Keep editing and any change take the question back.
use super::{Editor, Texts, button};
use crate::{
    app::Smoke,
    settings_pages::Page,
    shell::{
        compose_sheet::SECOND_TAP,
        style::{color, metric},
    },
};
use gpui::{AnyElement, Context, Role, Window, div, prelude::*, px, rgb};
use std::time::Instant;

/// Where a person goes from the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    /// Back to the keys: Cancel and Escape.
    Editor,
    /// Out of Settings: Done, and a tap beside the sheet.
    Sheet,
    /// To another page of Settings.
    Page(Page),
}

/// The question that was asked: about which key, when, and on which way.
#[derive(Debug)]
pub(super) struct Asked {
    key: (Editor, Texts),
    at: Instant,
    way: Leave,
}

impl Smoke {
    /// What the open editor would lose now.
    fn unsaved_key(&self, cx: &Context<Self>) -> Option<(Editor, Texts)> {
        let view = &self.shell.key_rows;
        let (editor, fields) = (view.page.editor.as_ref()?, view.fields.as_ref()?);
        let texts = fields.texts(cx);
        let start = view.start.as_ref()?;
        editor
            .unsaved(&texts, start)
            .then(|| (editor.clone(), texts))
    }

    /// Leaves the key editor, or asks first. With no editor open it goes at
    /// once.
    pub(crate) fn leave_settings_page(
        &mut self,
        way: Leave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        if let Some(key) = self.unsaved_key(cx) {
            match &self.shell.key_rows.asked {
                Some(asked) if asked.key == key => {
                    if now.saturating_duration_since(asked.at) < SECOND_TAP {
                        // A double tap did not read the question.
                        return;
                    }
                }
                _ => {
                    self.shell.key_rows.asked = Some(Asked { key, at: now, way });
                    cx.notify();
                    return;
                }
            }
        }
        match way {
            Leave::Editor => self.leave_key_editor(window, cx),
            Leave::Sheet => self.end_settings_modal(window, cx),
            Leave::Page(page) => self.show_settings_page(page, window, cx),
        }
    }

    /// The question, while it is about the key as it is now.
    pub(in crate::settings_sheet::view) fn unsaved_key_band(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let asked = self.shell.key_rows.asked.as_ref()?;
        if self.unsaved_key(cx).as_ref() != Some(&asked.key) {
            return None;
        }
        let way = asked.way;
        Some(
            div()
                .id("key-editor-unsaved")
                .debug_selector(|| "key-editor-unsaved".into())
                .role(Role::Alert)
                .bg(rgb(color::RAISED))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(metric::INLINE_GAP))
                .p(px(metric::INLINE_GAP))
                .child(div().flex_auto().child("This key is not saved."))
                .child(
                    button("key-editor-keep", "Keep editing", true).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.shell.key_rows.asked = None;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    button("key-editor-discard", "Discard", true).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.leave_settings_page(way, window, cx);
                        },
                    )),
                )
                .into_any_element(),
        )
    }
}

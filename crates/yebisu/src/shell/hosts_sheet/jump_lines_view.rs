//! U1: the jump hosts' `authorized_keys` lines in the key block (plan 3.9,
//! C1.5): one row per jump in route order with its title, the line or the
//! reason there is none, the exec note, Copy and Copy with Forward port….
//! The lines come from `sheprd_client::ssh::jump_line` on a worker, because
//! it reads the device key from the Keychain (as
//! `settings/key_ops/provider.rs:44-53` does).
use super::{
    jump_rows::{JumpLines, JumpRow},
    view::button,
};
use crate::{
    app::Smoke,
    hosts::route_messages,
    shell::style::{color, metric, radius, text},
    shell::text_size::TextPoints as _,
};
use gpui::{AnyElement, ClipboardItem, Context, div, prelude::*, px, rgb};
use herdr_ssh::PermitSet;
use std::collections::BTreeMap;

/// Why a jump has no line to copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LineError {
    /// Over sshd's 8 KB line limit.
    TooLong,
    /// The device key could not be read (the reason, from this iPad).
    Unavailable(String),
}

/// A jump's two lines: forwarding only, and with every local port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lines {
    pub(crate) plain: Result<String, LineError>,
    pub(crate) forward: Result<String, LineError>,
}

/// Makes a jump line for a set (the device key's line on iOS).
pub(crate) type LineSource = fn(&PermitSet) -> Result<String, LineError>;

/// The lines asked for and the ones the worker answered, each kept with
/// the set it was made for, so a line never outlives its route.
#[derive(Debug, Default)]
pub(crate) struct LineCache {
    asked: Vec<(String, PermitSet)>,
    lines: BTreeMap<String, (PermitSet, Lines)>,
    /// Host tests put a fake here; `None` is the platform's line.
    pub(crate) source: Option<LineSource>,
}

impl LineCache {
    /// Drops every line and request, so a sheet opened after the device key
    /// was replaced never shows a line made from the old key; a late answer
    /// to a dropped request is not kept.
    pub(crate) fn forget(&mut self) {
        self.asked.clear();
        self.lines.clear();
    }

    /// The answered lines of `row`, if they were made for its set.
    pub(crate) fn lines(&self, row: &JumpRow) -> Option<&Lines> {
        self.lines
            .get(&row.jump)
            .filter(|(set, _)| *set == row.set)
            .map(|(_, lines)| lines)
    }
}

/// The device key's jump line for `set`.
pub(crate) fn platform_line(set: &PermitSet) -> Result<String, LineError> {
    #[cfg(target_os = "ios")]
    {
        match sheprd_client::ssh::jump_line(set) {
            Ok(line) => Ok(line),
            Err(sheprd_client::Error::Ssh(sheprd_client::ssh::Error::JumpLine(_))) => {
                Err(LineError::TooLong)
            }
            Err(error) => Err(LineError::Unavailable(error.to_string())),
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = set;
        Err(LineError::Unavailable(
            "this build has no device key".into(),
        ))
    }
}

/// The text a row shows in place of its line.
pub(crate) fn line_text(row: &JumpRow, lines: Option<&Lines>) -> String {
    match lines.map(|lines| &lines.plain) {
        None => "Making the line…".into(),
        Some(Ok(line)) => line.clone(),
        Some(Err(LineError::TooLong)) => route_messages::line_too_long(&row.jump),
        Some(Err(LineError::Unavailable(reason))) => {
            format!("The line for {} is unavailable: {reason}", row.jump)
        }
    }
}

/// The QA mark of row `index`: one constant per row, as the id check
/// needs (`scripts/ios/qa-ax-ids-check.py`). Its label is the line, so
/// `testJumpLine` reads the line the app shows.
fn row_mark(index: usize, label: String) -> Option<AnyElement> {
    match index {
        0 => crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_JUMP_LINE_0, label),
        1 => crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_JUMP_LINE_1, label),
        2 => crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_JUMP_LINE_2, label),
        3 => crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_JUMP_LINE_3, label),
        _ => None,
    }
}

impl Smoke {
    /// Asks the worker for the rows' lines unless they were asked already.
    pub(super) fn hosts_request_jump_lines(&mut self, rows: &[JumpRow], cx: &mut Context<Self>) {
        let wanted: Vec<(String, PermitSet)> = rows
            .iter()
            .map(|row| (row.jump.clone(), row.set.clone()))
            .collect();
        let cache = &mut self.shell.hosts_sheet.lines;
        if cache.asked == wanted {
            return;
        }
        cache.asked = wanted.clone();
        if wanted.is_empty() {
            return;
        }
        let source = cache.source.unwrap_or(platform_line);
        let work = cx.background_executor().spawn(async move {
            wanted
                .into_iter()
                .map(|(jump, set)| {
                    let lines = Lines {
                        plain: source(&set),
                        forward: source(&set.with_localhost_any()),
                    };
                    (jump, set, lines)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |weak, cx| {
            let answered = work.await;
            let _ = weak.update(cx, |this, cx| {
                let cache = &mut this.shell.hosts_sheet.lines;
                for (jump, set, lines) in answered {
                    if cache
                        .asked
                        .iter()
                        .any(|asked| asked.0 == jump && asked.1 == set)
                    {
                        cache.lines.insert(jump, (set, lines));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The rows under this iPad's own line, and the drop notes.
    pub(super) fn jump_lines_block(
        &mut self,
        lines: &JumpLines,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if lines.rows.is_empty() && lines.drops.is_empty() {
            return None;
        }
        self.hosts_request_jump_lines(&lines.rows, cx);
        let mut block = div()
            .id("jump-lines")
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP));
        for (index, row) in lines.rows.iter().enumerate() {
            block = block.child(self.jump_row(index, row, cx));
        }
        for note in &lines.drops {
            block = block.child(div().text_color(rgb(color::MUTED)).child(note.clone()));
        }
        Some(block.into_any_element())
    }

    fn jump_row(&self, index: usize, row: &JumpRow, cx: &mut Context<Self>) -> AnyElement {
        let answered = self.shell.hosts_sheet.lines.lines(row).cloned();
        let shown = line_text(row, answered.as_ref());
        let label = match answered.as_ref().map(|lines| &lines.plain) {
            Some(Ok(line)) => line.clone(),
            _ => row.title(),
        };
        let plain = answered
            .as_ref()
            .and_then(|lines| lines.plain.as_ref().ok().cloned());
        let forward = answered
            .as_ref()
            .and_then(|lines| lines.forward.as_ref().ok().cloned());
        let copy = button(format!("jump-copy-{index}"), "Copy", plain.is_some(), false).on_click(
            cx.listener(move |_, _, _, cx| {
                if let Some(line) = &plain {
                    check_tap!(@copying(yebisu_check::event::Field::HostForm, line));
                    cx.write_to_clipboard(ClipboardItem::new_string(line.clone()));
                }
            }),
        );
        let copy_forward = button(
            format!("jump-copy-forward-{index}"),
            "Copy with Forward port…",
            forward.is_some(),
            false,
        )
        .aria_label(row.forward_label())
        .on_click(cx.listener(move |_, _, _, cx| {
            if let Some(line) = &forward {
                check_tap!(@copying(yebisu_check::event::Field::HostForm, line));
                cx.write_to_clipboard(ClipboardItem::new_string(line.clone()));
            }
        }));
        div()
            .id(("jump-line", index))
            .relative()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .child(div().child(row.title()))
            .children(
                row.install_note()
                    .map(|note| div().text_color(rgb(color::ACCENT)).child(note)),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(px(metric::INSET))
                    .py(px(metric::ROW_GAP))
                    .rounded(px(radius::CONTROL))
                    .border_1()
                    .border_color(rgb(color::RAISED))
                    .bg(rgb(color::BACKGROUND))
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .font_family("SauceCodePro Nerd Font Mono")
                    .child(shown),
            )
            .child(div().text_color(rgb(color::MUTED)).child(row.exec_note()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(metric::INLINE_GAP))
                    .child(copy)
                    .child(copy_forward)
                    .child(
                        div()
                            .text_color(rgb(color::MUTED))
                            .child(row.forward_label()),
                    ),
            )
            .children(row_mark(index, label))
            .into_any_element()
    }
}

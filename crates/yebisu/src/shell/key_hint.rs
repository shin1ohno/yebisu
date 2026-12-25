//! The key that does what a tap just did, shown for a moment in the status
//! bar while a hardware keyboard is attached: `⌘3 · Focus Tab 3` after a tap
//! on the third tab. Each command is shown a few times per launch, and
//! Settings › Shortcuts turns the hints off.
use super::style::{color, metric};
use crate::{actions::presentation, app::Smoke};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};
use sheprd_commands::Command;
use std::time::Duration;

/// How long a hint stays.
pub(crate) const SHOWN_FOR: Duration = Duration::from_secs(4);
/// How often one command's hint shows in one launch.
const TIMES: u8 = 3;

#[derive(Debug, Default)]
pub(crate) struct KeyHintState {
    /// Settings › Shortcuts › Shortcut hints is Off.
    pub(crate) off: bool,
    shown: Option<String>,
    /// Counts hints, so an earlier hint's timer leaves a later one alone.
    serial: u64,
    times: Vec<(Command, u8)>,
}

impl KeyHintState {
    /// Counts one showing of `command`; false once it was shown enough.
    fn count(&mut self, command: Command) -> bool {
        let at = self.times.iter().position(|(known, _)| *known == command);
        let index = at.unwrap_or_else(|| {
            self.times.push((command, 0));
            self.times.len() - 1
        });
        self.times.get_mut(index).is_some_and(|(_, times)| {
            let shows = *times < TIMES;
            *times += u8::from(shows);
            shows
        })
    }
}

impl Smoke {
    /// A tap did what `command` does.
    pub(crate) fn hint_key(&mut self, command: Command, cx: &mut Context<Self>) {
        self.shell.key_hint.shown = None;
        if self.shell.key_hint.off
            || !self.hardware_keyboard_attached()
            || crate::actions::key_path_masked(&self.terminal, &self.actions)
        {
            return;
        }
        let Some(row) = crate::actions::catalog(&self.terminal)
            .into_iter()
            .find(|row| row.info.command == command)
        else {
            return;
        };
        let keys = presentation::shortcut_labels(&self.terminal, &self.actions, &row);
        let Some(key) = keys.first() else {
            return;
        };
        if !self.shell.key_hint.count(command) {
            return;
        }
        let hint = &mut self.shell.key_hint;
        hint.shown = Some(format!("{key} · {}", row.label));
        hint.serial = hint.serial.wrapping_add(1);
        let serial = hint.serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN_FOR).await;
            // The view may be gone with its window.
            let _ = this.update(cx, |this, cx| {
                if this.shell.key_hint.serial == serial {
                    this.shell.key_hint.shown = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_key_hint(&self) -> Option<AnyElement> {
        let hint = self.shell.key_hint.shown.clone()?;
        Some(
            div()
                .id("shell-key-hint")
                .debug_selector(|| "shell-key-hint".into())
                .min_w_0()
                .truncate()
                .px(px(metric::SMALL_INSET))
                .text_color(rgb(color::MUTED))
                .child(hint)
                .into_any_element(),
        )
    }

    #[cfg(test)]
    pub(crate) fn key_hint(&self) -> Option<&str> {
        self.shell.key_hint.shown.as_deref()
    }
}

#[cfg(test)]
#[path = "key_hint_tests.rs"]
mod tests;

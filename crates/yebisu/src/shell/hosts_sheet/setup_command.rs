//! One command that allows this iPad on a computer, ready to paste into a
//! terminal there. yebisu signs in with its own key only (docs/parity/
//! ssh-client-changes.md), so the first key has to be added on the computer.
use crate::{app::Smoke, shell::style::color};
use gpui::{AnyElement, Context, div, prelude::*, rgb};

const LABEL: &str = "Copy setup command";
const DETAIL: &str = "Paste the command into a terminal on the host once, or add the line to ~/.ssh/authorized_keys.";

/// The command for `line`, the key's `authorized_keys` line. A file whose
/// last line has no end keeps that line, and nothing in the file is lost; one
/// its owner may only read is made writable first, as `ssh` wants it.
///
/// No shell can read more than the key in it: a key has no quote or
/// backslash, and only its comment could, where neither matters.
pub(super) fn command(line: &str) -> String {
    let line = line.trim().replace(['\'', '\\'], "");
    format!(
        "mkdir -p -m 700 ~/.ssh && touch ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys && printf '\\n%s\\n' '{line}' >> ~/.ssh/authorized_keys"
    )
}

impl Smoke {
    /// The button beside Copy authorized_keys line, and what both are for.
    pub(super) fn setup_command(
        &self,
        ready: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoIterator<Item = AnyElement> + use<> {
        let copy = super::view::button("key-copy-command", LABEL, ready, false)
            .when(!ready, |button| {
                button.a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.setup.busy
                    && this.hosts_key_line().is_some()
                    && this.copy_device_key_as(command, cx)
                {
                    this.setup.status = "Copied the setup command.".into();
                    cx.notify();
                }
            }));
        let detail = div().text_color(rgb(color::MUTED)).child(DETAIL);
        [copy.into_any_element(), detail.into_any_element()]
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "setup_command_tests.rs"]
mod tests;

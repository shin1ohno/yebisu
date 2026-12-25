//! What to do on a host that has no Herdr (herdr-app#1505): text only. This
//! app installs nothing on a host and runs nothing there for it; whether it
//! ever may is the owner's decision. The command is the one Herdr documents at
//! <https://herdr.dev/core/>, shown for the user to read and run there.
use crate::{
    app::Smoke,
    shell::{
        add_host::Notice,
        style::{color, metric, radius},
    },
};
use gpui::{AnyElement, div, prelude::*, px, rgb};

const COMMAND: &str = "curl -fsSL https://releases.herdr.dev/core/install.sh | sh";

/// Only after a sign-in that worked and found no Herdr: never for a refused
/// key, a changed host key or a Herdr that is there.
fn guided(notice: Option<&Notice>) -> bool {
    matches!(notice, Some(Notice::NoHerdr))
}

/// What is missing and where it goes, the command, and what comes after.
fn lines(target: &str) -> [String; 3] {
    [
        format!(
            "herdr-core is missing on {target}. Herdr's installer puts it in ~/.local/bin there. This iPad installs nothing; to install it, run this on {target} yourself:"
        ),
        COMMAND.into(),
        "Then tap Retry.".into(),
    ]
}

impl Smoke {
    /// Under the "no Herdr" notice of the sign-in step.
    pub(super) fn install_guide(&self) -> Option<AnyElement> {
        let session = self.shell.hosts_sheet.add.as_ref()?;
        if !guided(session.notice.as_ref()) {
            return None;
        }
        let [what, command, then] = lines(session.flow.typed_host.trim());
        let command = div()
            .p(px(metric::INSET))
            .rounded(radius::of(radius::CONTROL))
            .bg(rgb(color::BACKGROUND))
            .font_family("SauceCodePro Nerd Font Mono")
            .child(command);
        Some(
            div()
                .id("host-install-guide")
                .debug_selector(|| "host-install-guide".into())
                .flex()
                .flex_col()
                .gap(px(metric::INLINE_GAP))
                .text_color(rgb(color::MUTED))
                .child(what)
                .child(command)
                .child(then)
                .into_any_element(),
        )
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "install_guide_tests.rs"]
mod tests;

//! P15 content mounted inside P11's production modal. Remote reads fail closed.
pub(crate) mod editor;
mod editor_view;
pub(crate) mod field;
pub(crate) mod publication;
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
pub(crate) mod qa;
mod worker;
use crate::{
    app::Smoke,
    host_settings::{authority::owner, display::Display, service::Service},
    settings_pages::Page,
    theme_picker::{Palette, SUPPORTED},
};
use gpui::{AnyElement, Context, div, prelude::*, rgb};
use std::time::Instant;

impl Smoke {
    /// A snapshot is projected only through the live entry and authority fence.
    pub(crate) fn host_settings_status(&self) -> (String, Display) {
        let target = self.terminal.reconnect.target.clone();
        let status = Service::global().status(Instant::now());
        let path = self
            .host_entry
            .draft
            .as_ref()
            .filter(|draft| {
                self.host_entry_current()
                    && draft.identity.target == target
                    && draft.token.as_ref().is_some_and(|token| {
                        crate::hosts::settings_file_guard::current_epoch() == Some(token.epoch)
                    })
            })
            .and_then(|draft| draft.saved.as_ref())
            .map(|file| file.path.as_str());
        let availability = if !self.terminal.live.connected {
            crate::host_settings::availability::Availability::Disconnected.message()
        } else if let Some(error) = &self.host_entry_diagnostic {
            crate::host_settings::availability::Availability::of(error).message()
        } else if owner().can_preview_read(&target, self.terminal.link.generation) {
            "Ready — use Save & Read or Read again"
        } else {
            crate::host_settings::availability::Availability::CredentialUnavailable.message()
        };
        let shown = publication::projected_display(publication::Projection {
            fence: self.host_entry_fence.as_ref(),
            coordinator: &self.host_entry,
            active: self.settings_modal && self.settings_page == Page::Appearance,
            connected: self.terminal.live.connected,
            target: &target,
            generation: self.terminal.link.generation,
            status: &status,
            path,
            preview: availability,
        });
        (target, shown)
    }

    pub(crate) fn choose_local_theme(&mut self, palette: Palette, cx: &mut Context<Self>) {
        let values = self.settings_values();
        let Some(host) = &mut self.settings else {
            return;
        };
        host.edit(values);
        host.choose_theme(palette);
        self.local_theme = palette;
        host.flush();
        self.observation
            .record(serde_json::json!({"kind":"theme-selected", "theme":palette.key()}));
        cx.notify();
    }

    pub(crate) fn render_p15_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let (target, shown) = self.host_settings_status();
        let host_line = host_line(&target);
        // The line as painted, for the Simulator test (qa.state `settings_host_line`).
        crate::qa_ax::report("settings_host_line", || host_line.clone().into());
        // The texts under it, exactly as painted (qa.state `settings_host_texts`).
        crate::qa_ax::report("settings_host_texts", || {
            serde_json::json!(host_settings_texts(&shown))
        });
        let mut content = div().flex().flex_col().gap_2().child("Terminal theme");
        if self.settings.is_some() {
            content = content.children(SUPPORTED.iter().copied().map(|palette| {
                div()
                    .id(palette.key())
                    .debug_selector(move || palette.key().to_owned())
                    .role(gpui::Role::Button)
                    .aria_label(palette.label())
                    .min_h(gpui::px(44.))
                    .p_2()
                    .bg(rgb(if palette == self.local_theme {
                        0x3b4252
                    } else {
                        0x101419
                    }))
                    .child(format!(
                        "{}{}",
                        palette.label(),
                        if palette == self.local_theme {
                            " · selected"
                        } else {
                            ""
                        }
                    ))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.choose_local_theme(palette, cx)),
                    )
                    .children(theme_mark(palette))
            }));
        } else {
            content = content.child("Local settings unavailable");
        }
        content
            .child("Host settings · read-only")
            .child(self.render_host_entry(cx))
            .child(host_line)
            .child(shown.path)
            .child(
                div()
                    .id("host-settings-status")
                    .debug_selector(|| "host-settings-status".into())
                    .child(shown.status),
            )
            .children(shown.detail)
            .child(STATE_NOTE)
            .into_any_element()
    }
}

#[cfg(target_os = "ios")]
pub(crate) fn settings_root() -> Option<std::path::PathBuf> {
    let root = sheprd_client::local_path::state_dir()?;
    #[cfg(all(target_abi = "sim", feature = "test-support"))]
    if entry_fixture_enabled() {
        return Some(root.join("p15-entry-qa"));
    }
    Some(root)
}
#[cfg(all(not(target_os = "ios"), not(test)))]
fn settings_root() -> Option<std::path::PathBuf> {
    None
}
/// Where a host test keeps the owner's settings-file entries.
#[cfg(all(not(target_os = "ios"), test))]
pub(crate) static TEST_ROOT: std::sync::Mutex<Option<std::path::PathBuf>> =
    std::sync::Mutex::new(None);
#[cfg(all(not(target_os = "ios"), test))]
fn settings_root() -> Option<std::path::PathBuf> {
    TEST_ROOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn host_settings_texts(shown: &Display) -> Vec<&str> {
    std::iter::once(shown.path.as_str())
        .chain(std::iter::once(shown.status.as_str()))
        .chain(shown.detail.as_deref())
        .chain(std::iter::once(STATE_NOTE))
        .collect()
}

#[cfg(any(
    all(test, not(target_os = "ios")),
    all(target_os = "ios", target_abi = "sim", feature = "test-support")
))]
pub(crate) const ENTRY_ALPHA: &str = "qa@alpha.p15-entry.invalid";
#[cfg(any(
    all(test, not(target_os = "ios")),
    all(target_os = "ios", target_abi = "sim", feature = "test-support")
))]
pub(crate) const ENTRY_BETA: &str = "qa@beta.p15-entry.invalid";
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn entry_fixture_enabled() -> bool {
    std::env::var_os("YEBISU_P15_ENTRY_QA").is_some()
}
#[cfg(any(
    all(test, not(target_os = "ios")),
    all(target_os = "ios", target_abi = "sim", feature = "test-support")
))]
pub(crate) fn entry_fixture_connect<T>(
    enabled: bool,
    target: &str,
    connect: impl FnOnce() -> crate::Result<T>,
) -> crate::Result<T> {
    if enabled && !matches!(target, ENTRY_ALPHA | ENTRY_BETA) {
        return Err(crate::Error::SettingsFileFixtureTarget);
    }
    connect()
}

/// The fail-closed lines under the host line.
pub(crate) const PATH_LINE: &str = "File path unavailable";
pub(crate) const STATE_NOTE: &str = "File settings only; daemon-effective state unverified";

/// The settings page's host line for the selected host `target`.
pub(crate) fn host_line(target: &str) -> String {
    if target.is_empty() {
        "No selected host".to_owned()
    } else {
        format!("Host: {target}")
    }
}

/// The palette choice's QA accessibility mark (UI test redesign S6), labelled
/// with the palette's own label.
fn theme_mark(palette: Palette) -> Option<AnyElement> {
    use crate::qa_ax::ids;
    match palette {
        Palette::OwnerDefault => {
            crate::qa_ax::mark(ids::SETTINGS_THEME_OWNER_DEFAULT, palette.label())
        }
        Palette::HighContrast => {
            crate::qa_ax::mark(ids::SETTINGS_THEME_HIGH_CONTRAST, palette.label())
        }
    }
}

#[cfg(test)]
#[path = "host_settings/view_tests.rs"]
mod tests;

#[cfg(all(test, not(target_os = "ios")))]
#[path = "host_settings/page_receiving_tests.rs"]
mod host_settings_receiving_tests;

#[cfg(all(test, not(target_os = "ios")))]
#[path = "host_settings/entry_receiving_tests.rs"]
mod host_settings_entry_receiving_tests;

//! P15 content mounted inside P11's production modal. Remote reads fail closed.
mod editor;
mod field;
mod worker;
use crate::{
    app::Smoke,
    host_settings::{
        authority::{Selection, owner},
        display::{Display, display},
        service::Service,
    },
    settings_pages::Page,
    theme_picker::{Palette, SUPPORTED},
};
use gpui::{AnyElement, Context, div, prelude::*, rgb};
use std::time::{Duration, Instant};

/// How often the page repaints while a read is outstanding, and for how long.
const REPAINT: Duration = Duration::from_millis(200);
const REPAINT_TICKS: u32 = 150;

impl Smoke {
    /// The selected host and what the page says about its file, right now.
    pub(crate) fn host_settings_status(&self) -> (String, Display) {
        let target = self.terminal.reconnect.target.clone();
        let status = Service::global().status(Instant::now());
        let path = owner()
            .selected()
            .filter(|selection| selection.host == target)
            .and_then(|selection| selection.path);
        let shown = display(
            self.terminal.live.connected,
            &target,
            self.terminal.link.generation,
            &status,
            path.as_deref(),
        );
        (target, shown)
    }

    /// Called when the Appearance page opens: invalidates every earlier read,
    /// then reads the owner-entered file of the selected host off this thread.
    pub(crate) fn begin_host_settings_read(&mut self, cx: &mut Context<Self>) {
        self.end_host_settings_read();
        let host = self.terminal.reconnect.target.clone();
        if host.is_empty() {
            return;
        }
        let epoch = owner().view_epoch();
        let work = cx
            .background_executor()
            .spawn(async move { load_selection(&host) });
        cx.spawn(async move |weak, cx| {
            let selection = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.start_host_settings_read(selection, epoch, cx)
            });
        })
        .detach();
    }

    fn start_host_settings_read(
        &mut self,
        selection: Selection,
        epoch: u64,
        cx: &mut Context<Self>,
    ) {
        // The page may have closed, changed or reopened while the file was read.
        let current = self.settings_modal
            && self.settings_page == Page::Appearance
            && owner().view_epoch() == epoch
            && selection.host == self.terminal.reconnect.target;
        if !current || owner().select(selection).is_err() {
            return;
        }
        Service::global().begin(self.terminal.link.generation, Instant::now());
        cx.notify();
        cx.spawn(async move |weak, cx| {
            for _ in 0..REPAINT_TICKS {
                cx.background_executor().timer(REPAINT).await;
                let Ok(settled) = weak.update(cx, |this, cx| {
                    cx.notify();
                    !this.settings_modal || !Service::global().status(Instant::now()).loading()
                }) else {
                    return;
                };
                if settled {
                    return;
                }
            }
        })
        .detach();
    }

    /// The page closed or changed: nothing of the read may publish any more.
    pub(crate) fn end_host_settings_read(&mut self) {
        owner().deselect();
        Service::global().cancel();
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
            serde_json::json!(
                std::iter::once(shown.path.as_str())
                    .chain(std::iter::once(shown.status.as_str()))
                    .chain(shown.detail.as_deref())
                    .chain(std::iter::once(STATE_NOTE))
                    .collect::<Vec<_>>()
            )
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

/// The owner's entry for `host` (path and reader approval), read off the UI thread.
fn load_selection(host: &str) -> Selection {
    let entry = settings_root()
        .and_then(|root| crate::hosts::Store { root }.settings_file(host).ok())
        .flatten();
    Selection {
        host: host.to_owned(),
        reader_approved: entry.as_ref().is_some_and(|file| file.reader_approved),
        path: entry.map(|file| file.path),
    }
}

#[cfg(target_os = "ios")]
fn settings_root() -> Option<std::path::PathBuf> {
    sheprd_client::local_path::state_dir()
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
mod receiving_tests;

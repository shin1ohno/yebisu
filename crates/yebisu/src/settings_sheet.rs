mod view;
pub(crate) use view::button;
// Modal adapter shared by production sheet and nested confirmation.
use crate::app::Smoke;
use gpui::{Context, Window};

impl Smoke {
    pub(crate) fn begin_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_modal {
            return;
        }
        self.settings_modal = true;
        self.actions.host_keys.clear_press();
        self.actions.key_status = None;
        if let Some(host) = &mut self.settings {
            host.keys.view_open();
        }
        self.key_ticket = None;
        self.read_key_on_page_open(cx);
        if self.settings_page == crate::settings_pages::Page::Appearance {
            self.open_host_entry(cx);
        }
        if self.settings_fonts.is_empty() && !self.settings_fonts_loading {
            self.settings_fonts_loading = true;
            let text_system = cx.text_system().clone();
            let work = cx.background_executor().spawn(async move {
                let mut fonts = text_system.all_font_names();
                fonts.retain(|family| {
                    crate::settings::font::TerminalFont {
                        size: None,
                        family: family.clone(),
                    }
                    .validate()
                    .is_ok()
                });
                fonts.sort();
                fonts.dedup();
                fonts
            });
            cx.spawn(async move |weak, cx| {
                let fonts = work.await;
                let _ = weak.update(cx, |this, cx| {
                    this.complete_settings_font_enumeration(fonts, cx);
                });
            })
            .detach();
        }
        self.actions.palette.retire();
        self.handoff.sync(None);
        self.handoff.select_mode = false;
        // The sheet has the keys from here on; a composition in the terminal
        // is committed there now, not with the next key.
        self.sync_input(Some(window), cx);
        cx.notify();
    }

    /// The page with the iPad's SSH public key reads it when it opens, as
    /// Add host does (shell/hosts_sheet/actions.rs): on the device-key
    /// worker, never this thread, with the page's usual failure line. The
    /// page's Read button stays as the retry. A read still running for an
    /// earlier opening cannot show its key here (key_ops.rs drops it), so
    /// this opening reads as soon as that one ends.
    pub(crate) fn read_key_on_page_open(&mut self, cx: &mut Context<Self>) {
        if self.settings_page != crate::settings_pages::Page::DeviceKey {
            return;
        }
        let earlier = self.settings.as_ref().is_some_and(|host| host.keys.busy());
        if !earlier {
            self.read_device_key(cx);
        } else if self.key_provider_preflight("read")
            && let Some(host) = &mut self.settings
        {
            host.keys.read_after_earlier_view();
        }
    }

    pub(crate) fn complete_settings_font_enumeration(
        &mut self,
        fonts: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.settings_fonts = fonts;
        self.settings_fonts_loading = false;
        cx.notify();
    }

    pub(crate) fn end_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_modal {
            return;
        }
        self.key_ticket = None;
        if let Some(host) = &mut self.settings {
            host.keys.view_open();
        }
        self.retire_host_entry(cx);
        self.poll_settings(cx);
        self.settings_modal = false;
        self.sync_input(Some(window), cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod production_tests;

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
mod observer_qa;
#[cfg(all(target_os = "ios", target_abi = "sim", not(feature = "test-support")))]
mod qa;

#[cfg(test)]
mod preflight_tests;
#[cfg(test)]
mod publication_tests;

#[cfg(test)]
mod publication_reproducers;

#[cfg(test)]
#[path = "settings_sheet/tests/wave_one.rs"]
mod wave_one_tests;

#[cfg(test)]
#[path = "settings_sheet/tests/key_on_open.rs"]
mod key_on_open_tests;

#[cfg(test)]
#[path = "settings_sheet/tests/window_controls.rs"]
mod window_controls_tests;

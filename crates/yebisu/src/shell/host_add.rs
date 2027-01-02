//! The + on every machine row of the sidebar (F27), wide and in the compact
//! drawer: one tap starts a space on that machine. A machine that is not
//! connected opens New space with it already chosen, since its Herdr is not
//! known before it answers.
use super::{
    HerdrKind,
    sidebar::{icons::Icon, model::HostLink},
    sidebar_list::ListHost,
};
use crate::app::Smoke;
use gpui::{AnyElement, ClickEvent, Context, Role, div, prelude::*, px};

/// The Herdr a new space goes to on `host`, or `None` when the machine must
/// be asked first. With both answering, the one on screen, else Herdr 2, as
/// New space chooses.
pub(crate) fn add_kind(host: &ListHost, on_screen: HerdrKind) -> Option<HerdrKind> {
    let mut kinds = host
        .connections
        .iter()
        .filter(|connection| connection.link == HostLink::Connected)
        .map(|connection| connection.kind)
        .collect::<Vec<_>>();
    kinds.sort();
    if host.selected && kinds.contains(&on_screen) {
        return Some(on_screen);
    }
    kinds.pop()
}

impl Smoke {
    /// The row's +, before its arrow.
    pub(in crate::shell) fn host_add_button(
        &self,
        host: &ListHost,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = host.name.destination().to_owned();
        let kind = add_kind(host, self.terminal.herdr_kind());
        let id = format!("sidebar-host-add-{target}");
        div()
            .id(gpui::ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .role(Role::Button)
            .aria_label(format!("New space on {}", host.name))
            .size(px(super::style::metric::TOUCH))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .child(Icon::Add.draw(super::style::color::MUTED))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                // The second tap of a double tap is not a second space.
                if event.click_count() > 1 {
                    return;
                }
                window.dismiss_virtual_keyboard();
                match kind {
                    Some(kind) => this.add_space_on(&target, kind, cx),
                    None => this.open_new_space_on(&target, cx),
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// Starts a space on the connected `host`, as New space's Create does.
    fn add_space_on(&mut self, host: &str, kind: HerdrKind, cx: &mut Context<Self>) {
        if self.input_modal() {
            return;
        }
        if let Err(error) = self.check_space_connection() {
            self.terminal.live.status = error.to_string();
            return;
        }
        if kind == HerdrKind::Herdr1 {
            // `start_space` dials a machine that cannot take the command now
            // (one is on its way, a popup is open); this one is connected, so
            // say why instead.
            self.select_host_kind(host, kind);
            let reason = crate::actions::catalog(&self.terminal)
                .into_iter()
                .find(|action| action.info.command == sheprd_commands::Command::Workspace)
                .and_then(|action| action.reason);
            if let Some(reason) = reason
                && self.terminal.live.connected
            {
                self.terminal.live.status = reason;
                return;
            }
        }
        self.shell.sidebar.reveal_host(host);
        crate::qa_ax::count("host_add");
        self.start_space(host.to_owned(), kind, cx);
        self.close_list_over_terminal();
    }
}

#[cfg(test)]
#[path = "host_add_tests.rs"]
mod tests;

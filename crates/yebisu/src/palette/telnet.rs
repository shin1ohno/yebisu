//! `telnet <address> [port]` typed in the palette opens a tab that runs
//! telnet on the connected host (App Store review 8293375600). It adds no
//! control: the row appears only for that text, and says that the way from
//! the host to the address is not encrypted.
use super::model::Selection;
use crate::{
    app::Smoke,
    core::{Command, tab_program::Telnet},
    shell::style::{color, metric, tint},
};
use gpui::{prelude::*, *};

const HERDR2_ONLY: &str = "Telnet needs a connected Herdr 2 space";
const USAGE: &str = "Type an address, and a port if it is not 23: telnet 10.0.0.5 2323";

/// How to go on after the word alone.
pub(super) fn usage(query: &str) -> Option<&'static str> {
    let word = query.split_whitespace().next()?;
    (word.eq_ignore_ascii_case("telnet") && Telnet::parse(query).is_none()).then_some(USAGE)
}

impl Smoke {
    /// Opens the tab the palette's text names.
    pub(super) fn run_palette_telnet(&mut self, query: &str) -> Result<(), String> {
        let telnet = Telnet::parse(query).ok_or(USAGE)?;
        if !self.terminal.core_mode || !self.terminal.live.connected {
            return Err(HERDR2_ONLY.into());
        }
        self.try_core_command(Command::RunTab(telnet.program()))
            .map_err(|error| error.to_string())
    }

    pub(super) fn palette_telnet_row(
        &self,
        query: &str,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let telnet = Telnet::parse(query)?;
        let host = self.setup.host_name(&self.terminal.reconnect.target);
        let (address, port) = (telnet.address(), telnet.port());
        let label = format!("Telnet to {address}, port {port}, from {host}");
        let detail = if self.terminal.core_mode {
            format!("Opens a tab. Not encrypted between {host} and {address}.")
        } else {
            HERDR2_ONLY.into()
        };
        Some(
            div()
                .id("palette-telnet")
                .debug_selector(|| "palette-telnet".into())
                .role(Role::Button)
                .aria_label(label.clone())
                .min_h(px(metric::TOUCH))
                .px_4()
                .py_2()
                .when(selected, |row| row.bg(Rgba::from(tint::SELECTED)))
                .child(label)
                .child(div().text_color(rgb(color::MUTED)).child(detail))
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(session) = this.actions.palette.session.as_mut() {
                        session.selected = Some(Selection::Telnet);
                    }
                    this.activate_palette(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}

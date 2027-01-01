//! Under which conditions an attempt begins: who is connected, what the keyboard
//! is, what the pane in front holds. Read where the recorder reads everything
//! else, from UIKit, the paint pass and the practice host's own state.
use super::{SAVED_HOST, core, state, with};
use crate::{
    app::Smoke,
    device_check::{acts, practice, tap},
};
use yebisu_check::event::{Header, PaneSize};

/// The header of the attempt that begins now. `built` has the commits.
pub(crate) fn header(app: &Smoke, built: &yebisu_check::result::Build) -> Header {
    let terminal = &app.terminal;
    let host = match practice::name(&terminal.reconnect.target) {
        _ if !terminal.open => "none",
        Some(host) => host,
        None => SAVED_HOST,
    };
    let practising = practice::name(&terminal.reconnect.target).filter(|_| terminal.open);
    let greeting = practising.and_then(|_| core::greeting(terminal.link.generation));
    let keys = &app.actions.host_keys;
    let prefix = practising.and_then(|_| keys.prefix_keystroke(terminal));
    let painted =
        with(|state| (state.canvas.focused(), state.native_language())).unwrap_or_default();
    let (focused, language) = painted;
    let focused = focused.filter(|_| practising.is_some());
    let scale = app.text_scale.in_force;
    let values = app.settings_values();
    let options = super::fields::options();
    Header {
        date: local_date(),
        commit: built.commit.clone(),
        sdk: built.sdk.clone(),
        host: host.to_owned(),
        kind: greeting.as_ref().map(|_| state::kind(terminal)),
        version: greeting.as_ref().map(|greeting| greeting.version.clone()),
        generation: greeting.as_ref().map(|greeting| greeting.generation),
        prefix: prefix.map(|prefix| prefix.unparse(gpui::OperatingSystem::Ios)),
        prefix_from: practising.map(|_| {
            if keys.uses_host_config(terminal, false) {
                "host".to_owned()
            } else {
                "default".to_owned()
            }
        }),
        hardware: Some(app.hardware_keyboard_attached()),
        language,
        highlight: Some(
            if app.handoff.keep_highlight_on_key {
                "keep"
            } else {
                "clear"
            }
            .to_owned(),
        ),
        report_all: practising.map(|_| terminal.input.report_all),
        host_report_all: practising
            .zip(focused.as_ref())
            .and_then(|(host, focused)| practice::reports_keys(host, &focused.pane)),
        composed: tap::composed(),
        pane: focused.as_ref().map(|focused| PaneSize {
            columns: focused.columns,
            rows: focused.rows,
            w: f32::from(focused.columns) * terminal.geometry.cell_width * scale,
            h: f32::from(focused.rows) * terminal.geometry.cell_height * scale,
        }),
        filled: focused.map(|focused| focused.filled),
        options: options
            .filter_map(|option| Some((option.to_owned(), acts::get(&values, option)?)))
            .collect(),
    }
}

/// The wall clock where the iPad is, with its offset.
fn local_date() -> String {
    chrono::Local::now()
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string()
}

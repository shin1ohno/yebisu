//! Checks the app runs alone on the device. Each says whether it passed and
//! what it measured, without a host, an address, a key or a name of the owner.
//! What a check has nothing to judge about is open: no failure, and no pass.
//!
//! The catalog names them (`{"do":"auto","name":"log"}`); [`NAMES`] lists those
//! without an argument. `log_has:CODE` and `log_lacks:CODE` look for a code the
//! diagnostics log got since the gesture began; `option:NAME=VALUE` compares a
//! setting in force and in the file, for example after a relaunch. The names of
//! `yebisu_check::review` are about the session's own files (`files`).
//!
//! | File | What is checked |
//! |---|---|
//! | `auto_files` | the record and the results of the session itself |
//! | `auto_log` | the diagnostics log |
//! | `auto_hosts` | what follows a hand's part with the prepared host |
//! | `auto_key` | this installation's key and the line yebisu shows of it |
//! | `auto_build` | what was built, installed and signed |
//! | `auto_look` | what a practice terminal paints, and the app's memory |
use super::acts::Turn;
use crate::{Error, Result, app::Smoke, settings::Values};
use gpui::{Context, FontId, FontStyle, FontWeight, TextSystem, px};
use serde_json::Value;
use std::path::{Path, PathBuf};
pub(super) use yebisu_check::review::Finding;
use yebisu_check::{
    catalog::Device,
    event::Event,
    result::{Build, Environment},
    review,
};

#[path = "auto_build.rs"]
mod build;
#[path = "auto_files.rs"]
mod files;
#[path = "auto_hosts.rs"]
mod hosts;
#[path = "auto_key.rs"]
pub(super) mod key;
#[path = "auto_log.rs"]
mod log;
#[path = "auto_look.rs"]
mod look;
pub(super) use files::Place;
#[cfg(target_os = "ios")]
pub(super) use key::KeyItem;

#[cfg(target_os = "ios")]
use super::auto_native as native;
#[cfg(not(target_os = "ios"))]
mod native {
    //! What the host tests see in place of UIKit and the Keychain: nothing, so
    //! no check that is about a device can pass there.
    use super::key::KeyItem;
    use std::{path::PathBuf, time::SystemTime};

    pub(super) fn model() -> String {
        String::new()
    }
    pub(super) fn os() -> String {
        String::new()
    }
    pub(super) fn screen_side() -> Option<f32> {
        None
    }
    pub(super) fn bundle_id() -> Option<String> {
        None
    }
    pub(super) fn bundle_path() -> Option<PathBuf> {
        None
    }
    pub(super) fn bundle_version() -> Option<(String, String)> {
        None
    }
    pub(super) fn process_started() -> Option<SystemTime> {
        None
    }
    pub(super) fn footprint() -> Option<u64> {
        None
    }
    pub(super) fn key_item(_: &str) -> crate::Result<Option<KeyItem>> {
        Ok(None)
    }
}

/// Every check without an argument.
const NAMES: &[&str] = &[
    // keep-sorted start
    "build",
    "bundle_files",
    "bundle_id",
    "cell_size",
    "cell_widths",
    "device",
    "fonts",
    "fork_pin",
    "fresh_settings",
    "hosts_file",
    "hosts_listed",
    "hosts_mark",
    "hosts_same",
    "key_apart",
    "key_comment",
    "key_copied",
    "key_enclave",
    "key_file",
    "key_group",
    "key_kept",
    "key_line",
    "key_mark",
    "key_same",
    "local_network",
    "log",
    "log_pid",
    "log_startup",
    "log_times",
    "log_window",
    "memory_metric",
    "memory_peak",
    "memory_tool",
    "old_key",
    "profile",
    "return_automatic",
    "row_size",
    "same_path",
    "same_pin",
    "settings_file",
    "settings_round_trip",
    "trusted_x1",
    "trusted_x2",
    // keep-sorted end
];
const LOG_HAS: &str = "log_has:";
const LOG_LACKS: &str = "log_lacks:";
const OPTION: &str = "option:";
const ROW: &str = "painted_row:";

const BUNDLE_ID: &str = "com.shin1ohno.yebisu";
/// The commit `scripts/ios/device.sh --session` built, `-dirty` when the tree
/// had changes that commit does not hold.
const COMMIT: Option<&str> = option_env!("YEBISU_COMMIT");
/// What `scripts/ios/bundle.sh` puts beside the executable.
const BUNDLED: &[&str] = &[
    // keep-sorted start
    "Fonts/SauceCodeProNerdFontMono-Bold.ttf",
    "Fonts/SauceCodeProNerdFontMono-BoldItalic.ttf",
    "Fonts/SauceCodeProNerdFontMono-Italic.ttf",
    "Fonts/SauceCodeProNerdFontMono-Regular.ttf",
    "Licenses/Apache-2.0.txt",
    "Licenses/NOTICE.md",
    // keep-sorted end
];
/// Prompt and status symbols terminal programs draw: terminal, folder, git
/// branch, a Powerline arrow and a check mark.
const GLYPHS: &[char] = &['\u{f120}', '\u{f07b}', '\u{e0a0}', '\u{e0b0}', '\u{f00c}'];
fn refuse<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::DeviceCheck(why.into()))
}

/// Where this build runs, from the build itself and, for the iPad app on a
/// Mac, from the system. No caller can say otherwise.
pub(super) fn environment() -> Environment {
    if cfg!(any(test, not(target_os = "ios"))) {
        Environment::HostTest
    } else if cfg!(target_abi = "sim") {
        Environment::Simulator
    } else if crate::reconnect::on_mac() {
        Environment::Mac
    } else {
        Environment::Device
    }
}

pub(super) fn build() -> Build {
    let version = native::bundle_version().map_or_else(
        || env!("CARGO_PKG_VERSION").to_owned(),
        |(version, number)| format!("{version} ({number})"),
    );
    Build {
        commit: COMMIT.unwrap_or("unknown").to_owned(),
        version,
        sdk: build::revision("herdr-uikit").unwrap_or_default(),
        fork: build::revision("sheprd-core-client").unwrap_or_default(),
        model: native::model(),
        os: native::os(),
        environment: environment(),
    }
}

/// Which of the sessions are for this device. A new iPad mini is known by its
/// screen.
pub(super) fn this_device() -> Device {
    Device::of(environment(), &native::model(), native::screen_side())
}

/// A check by its name in the catalog.
#[derive(Debug)]
enum Named<'a> {
    Plain,
    Log {
        code: &'a str,
        wanted: bool,
    },
    Option {
        option: &'a str,
        wanted: &'a str,
    },
    /// A row of the terminal reads exactly this.
    Row(&'a str),
    /// About the session's own files.
    Files,
}

/// Refuses a name no check has: that is a mistake of the catalog, not a
/// failed check.
fn named(name: &str) -> Result<Named<'_>> {
    if NAMES.contains(&name) {
        return Ok(Named::Plain);
    }
    match review::knows(name) {
        Some(Ok(())) => return Ok(Named::Files),
        Some(Err(why)) => return refuse(why),
        None => {}
    }
    if let Some(text) = name.strip_prefix(ROW).filter(|text| !text.is_empty()) {
        return Ok(Named::Row(text));
    }
    if let Some(rest) = name.strip_prefix(OPTION) {
        let Some((option, wanted)) = rest.split_once('=') else {
            return refuse(format!("{name} has no value"));
        };
        if super::acts::get(&Values::default(), option).is_none() {
            return refuse(format!("no option {option}"));
        }
        return Ok(Named::Option { option, wanted });
    }
    let (code, wanted) = if let Some(code) = name.strip_prefix(LOG_HAS) {
        (code, true)
    } else if let Some(code) = name.strip_prefix(LOG_LACKS) {
        (code, false)
    } else {
        return refuse(format!("no check {name}"));
    };
    let known = match code.strip_suffix('*') {
        Some(kind) => {
            let mut codes = crate::diagnostics::codes();
            !kind.is_empty() && codes.any(|code| code.starts_with(kind))
        }
        None => crate::diagnostics::is_code(code),
    };
    if !known {
        return refuse(format!("the log has no code {code}"));
    }
    Ok(Named::Log { code, wanted })
}

/// Why the catalog must not name the check `name`; `first` says that it runs
/// at the beginning of the owner's turn, where a look into the log would say
/// something about nothing.
#[cfg(test)]
pub(super) fn misnamed(name: &str, first: bool) -> Option<String> {
    match named(name) {
        Err(error) => Some(error.to_string()),
        Ok(Named::Log { .. }) if first => Some(format!("{name} runs before the hand did anything")),
        Ok(_) => None,
    }
}

/// The longest the check `name` may look in a gesture of this length.
#[cfg(test)]
fn longest(name: &str, planned: std::time::Duration) -> std::time::Duration {
    match named(name) {
        Ok(Named::Files) => files::patience(name, planned),
        Ok(Named::Row(_)) => look::PAINTED,
        Ok(Named::Log { .. }) => log::LOG_WAIT,
        _ if name == "cell_widths" => look::PAINTED,
        _ if name == "key_copied" => key::READ,
        _ if name == "key_same" => files::patience(name, planned),
        _ if name.starts_with("log") => log::LOG_WAIT,
        _ => std::time::Duration::ZERO,
    }
}

/// Starts the check `name`; its result is recorded as an event when it is
/// there, unless the attempt it belongs to (`turn`) is over by then.
pub(super) fn start(
    app: &mut Smoke,
    name: &str,
    turn: &Turn,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    let label = Label {
        name: name.to_owned(),
        turn: turn.clone(),
    };
    match named(name)? {
        Named::Files => files::review_files(label, cx)?,
        Named::Row(text) => look::row(label, text.to_owned(), cx),
        Named::Option { option, wanted } => {
            let (option, wanted) = (option.to_owned(), wanted.to_owned());
            let shown = app.settings_values();
            let root = settings_root(app)?;
            later(label, cx, move || {
                found(option_is(&root, &shown, &option, &wanted))
            });
        }
        Named::Log { code, wanted } => {
            log::code(label, log::path()?, code.to_owned(), wanted, cx);
        }
        Named::Plain => plain(app, label, cx)?,
    }
    Ok(())
}

fn plain(app: &mut Smoke, label: Label, cx: &mut Context<Smoke>) -> Result<()> {
    match label.name.as_str() {
        "build" => label.record(commit(COMMIT)),
        "device" => label.record(device(&build())),
        "bundle_id" => label.record(bundle_id(native::bundle_id().as_deref())),
        "fork_pin" => label.record(build::fork_pin()),
        "fonts" => {
            // The system lists its fonts slowly, as the font page knows.
            let system = cx.text_system().clone();
            let shown = app.terminal.font.family.clone();
            later(label, cx, move || fonts(&shown, &system));
        }
        "bundle_files" => later(label, cx, || match native::bundle_path() {
            Some(bundle) => bundle_files(&bundle),
            None => Finding::Bad("no app bundle".into()),
        }),
        "profile" => later(label, cx, || {
            build::profile(native::bundle_path().as_deref())
        }),
        "hosts_file" => {
            let root = state_dir()?;
            let listed = app.setup.hosts.clone();
            later(label, cx, move || found(hosts_file(&root, &listed)));
        }
        "settings_file" => {
            let root = settings_root(app)?;
            let saved = app.settings.as_ref().is_some_and(|host| host.ready());
            let shown = app.settings_values();
            later(label, cx, move || {
                found(settings_file(&root, &shown, saved))
            });
        }
        "return_automatic" => {
            let views = app.board.terminals(&app.terminal);
            let practice =
                views.filter(|view| super::practice::name(&view.reconnect.target).is_some());
            label.record(follow(
                practice.map(|view| view.reconnect.automatic).collect(),
            ));
        }
        "settings_round_trip" => {
            later(label, cx, || found(round_trip(&std::env::temp_dir())));
        }
        "fresh_settings" => {
            let shown = app.settings_values();
            later(label, cx, move || {
                found(fresh_settings(&std::env::temp_dir(), &shown))
            });
        }
        "hosts_listed" | "hosts_mark" | "hosts_same" | "local_network" | "same_path"
        | "same_pin" | "trusted_x1" | "trusted_x2" => hosts::start(app, label, cx)?,
        name if name.starts_with("log") => log::start(label, cx)?,
        name if name.contains("key") => key::start(app, label, cx)?,
        "cell_size" | "cell_widths" | "memory_metric" | "memory_peak" | "memory_tool"
        | "row_size" => look::start(label, cx),
        other => return refuse(format!("no check {other}")),
    }
    Ok(())
}

/// A running check: the name its result gets and the attempt that waits for
/// it.
struct Label {
    name: String,
    turn: Turn,
}

impl Label {
    fn record(self, found: Finding) {
        if self.turn.over() {
            return;
        }
        super::tap::record(|| Event::Auto {
            name: self.name,
            ok: found.is_good(),
            open: matches!(found, Finding::Open(_)),
            detail: found.text().to_owned(),
        });
    }
}

/// A finding of a check that says what is wrong as an error.
fn found(result: Result<String>) -> Finding {
    result.map_or_else(|error| Finding::Bad(error.to_string()), Finding::Good)
}

/// `Good` with what it measured, or `Bad` with the same.
fn judged(ok: bool, measured: impl Into<String>) -> Finding {
    if ok {
        Finding::Good(measured.into())
    } else {
        Finding::Bad(measured.into())
    }
}

/// Runs a check that reads files or asks the system for long off the UI
/// thread.
fn later(label: Label, cx: &mut Context<Smoke>, check: impl FnOnce() -> Finding + Send + 'static) {
    cx.background_executor()
        .spawn(async move { label.record(check()) })
        .detach();
}

fn commit(commit: Option<&str>) -> Finding {
    let Some(commit) = commit else {
        return judged(false, "the build does not know its commit");
    };
    let known = commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit());
    judged(known, commit)
}

fn device(build: &Build) -> Finding {
    let real = matches!(build.environment, Environment::Device | Environment::Mac);
    let known = !build.model.is_empty() && !build.os.is_empty();
    judged(real && known, format!("{} · {}", build.model, build.os))
}

fn bundle_id(found: Option<&str>) -> Finding {
    judged(found == Some(BUNDLE_ID), found.unwrap_or("none"))
}

fn bundle_files(bundle: &Path) -> Finding {
    let missing: Vec<&str> = BUNDLED
        .iter()
        .copied()
        .filter(|file| !bundle.join(file).is_file())
        .collect();
    if missing.is_empty() {
        judged(true, format!("{} files", BUNDLED.len()))
    } else {
        judged(false, format!("missing {}", missing.join(", ")))
    }
}

/// The bundled family is registered with four faces of its own, and each
/// draws the symbols and letters a terminal needs.
fn fonts(shown: &str, system: &TextSystem) -> Finding {
    let family = crate::settings_pages::fonts::TERMINAL_FAMILY;
    if !system.all_font_names().iter().any(|name| name == family) {
        return judged(false, format!("{family} is not registered"));
    }
    let mut faces: Vec<FontId> = Vec::new();
    for (weight, style) in [
        (FontWeight::NORMAL, FontStyle::Normal),
        (FontWeight::BOLD, FontStyle::Normal),
        (FontWeight::NORMAL, FontStyle::Italic),
        (FontWeight::BOLD, FontStyle::Italic),
    ] {
        let mut font = gpui::font(family);
        font.weight = weight;
        font.style = style;
        let id = system.resolve_font(&font);
        if let Some(glyph) = GLYPHS
            .iter()
            .chain(&['A', 'g', '0'])
            .find(|glyph| system.advance(id, px(14.), **glyph).is_err())
        {
            return judged(
                false,
                format!("{weight:?} {style:?} has no U+{:04X}", u32::from(*glyph)),
            );
        }
        if faces.contains(&id) {
            return judged(false, format!("{weight:?} {style:?} is another face"));
        }
        faces.push(id);
    }
    judged(true, format!("4 faces; the terminal uses {shown}"))
}

/// Every open view reconnects by itself (Return: Automatic).
fn follow(views: Vec<bool>) -> Finding {
    let waiting = views.iter().filter(|automatic| !**automatic).count();
    if views.is_empty() {
        return Finding::Open("no practice host is open".into());
    }
    judged(
        waiting == 0,
        format!("{} practice hosts, {waiting} wait for a tap", views.len()),
    )
}

/// Saves settings no default has into a directory of its own and reads them
/// back; the owner's file is not touched.
fn round_trip(scratch: &Path) -> Result<String> {
    let root = scratch.join(format!("yebisu-device-check-{}", std::process::id()));
    let written = changed();
    let read = crate::settings::save_copy(&root, &written)
        .and_then(|()| crate::settings::load_copy(&root));
    // Nothing of the check stays; a file left behind does no harm.
    let _ = std::fs::remove_dir_all(&root);
    if read? == written {
        Ok("written and read back".to_owned())
    } else {
        refuse("the file gave other settings back")
    }
}

/// Values that differ from the default in every option the file stores by
/// name, so a field that is not written shows.
pub(super) fn changed() -> Values {
    let mut values = Values {
        compact: true,
        terminal_priority: true,
        board_hidden: true,
        drag_select: false,
        copy_on_select: true,
        theme: crate::theme_picker::Palette::HighContrast,
        text_scale: crate::text_scale::TextScale::from_percent(125).unwrap_or_default(),
        ..Values::default()
    };
    values.font.size = Some(17.);
    for field in crate::settings::input_options::FIELDS {
        (field.set)(&mut values, !field.default);
    }
    values
}

/// Without a file of its own yebisu starts as it was installed. The owner's file
/// is left alone: this looks at a directory that never had one, and the gesture
/// has put every option back to what such a start gives.
fn fresh_settings(scratch: &Path, shown: &Values) -> Result<String> {
    let root = scratch.join(format!("yebisu-first-start-{}", std::process::id()));
    std::fs::create_dir_all(&root)?;
    let empty = !crate::settings::has_copy(&root);
    let loaded = crate::settings::load_copy(&root);
    let left = crate::settings::has_copy(&root);
    let _ = std::fs::remove_dir_all(&root);
    if !empty {
        return refuse("the new directory has a settings file");
    }
    let loaded = loaded?;
    if left {
        return refuse("reading the settings wrote a file");
    }
    if loaded != *shown {
        return refuse("yebisu runs with other settings than a first start");
    }
    Ok("no settings file, read without an error, and in force".to_owned())
}

fn settings_file(root: &Path, shown: &Values, saved: bool) -> Result<String> {
    if !saved {
        return refuse("the settings were not saved yet");
    }
    if crate::settings::load_copy(root)? == *shown {
        Ok("the file holds the shown settings".to_owned())
    } else {
        refuse("the file and the screen differ")
    }
}

/// The option has the value `wanted`, written as in the settings file, on the
/// screen and in the file.
fn option_is(root: &Path, shown: &Values, option: &str, wanted: &str) -> Result<String> {
    let is = |values: &Values| match super::acts::get(values, option) {
        Some(Value::String(text)) => text == wanted,
        Some(value) => serde_json::from_str(wanted).is_ok_and(|wanted: Value| wanted == value),
        None => false,
    };
    if !is(shown) {
        return refuse(format!("{option} is not {wanted}"));
    }
    if !is(&crate::settings::load_copy(root)?) {
        return refuse(format!("{option} is not {wanted} in the file"));
    }
    Ok(format!("{option} is {wanted}"))
}

/// The saved hosts are the listed ones, and the session wrote none of its own.
fn hosts_file(root: &Path, listed: &[String]) -> Result<String> {
    let practice = |host: &String| super::practice::name(host).is_some();
    let saved = crate::hosts::Store {
        root: root.to_owned(),
    }
    .load_hosts()
    // The reason can name a saved host, which is never recorded.
    .map_err(|_| Error::DeviceCheck("the saved hosts cannot be read".into()))?
    .targets;
    if saved.iter().any(practice) {
        return refuse("a practice host is in the saved hosts");
    }
    let listed: Vec<&String> = listed.iter().filter(|host| !practice(host)).collect();
    if saved.iter().collect::<Vec<_>>() != listed {
        return refuse(format!("{} saved, {} listed", saved.len(), listed.len()));
    }
    Ok(format!("{} saved hosts", saved.len()))
}

/// Where the settings file is that yebisu uses.
fn settings_root(app: &Smoke) -> Result<PathBuf> {
    match &app.settings {
        Some(host) => Ok(host.root.clone()),
        None => state_dir(),
    }
}

fn state_dir() -> Result<PathBuf> {
    sheprd_client::local_path::state_dir()
        .ok_or_else(|| Error::DeviceCheck("no state directory".into()))
}

#[cfg(test)]
#[path = "auto_tests.rs"]
mod tests;

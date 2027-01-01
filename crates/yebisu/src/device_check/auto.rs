//! Checks the app runs alone on the device. Each says whether it passed and
//! what it saw, without a host, an address, a key or a name of the owner.
//!
//! The catalog names them (`{"do":"auto","name":"log"}`); [`NAMES`] lists all.
//! `log_has:CODE` and `log_lacks:CODE` look for a code the diagnostics log got
//! since the gesture began; `option:NAME=VALUE` compares a setting in force
//! and in the file, for example after a relaunch.
use super::acts::Turn;
use crate::{Error, Result, app::Smoke, settings::Values};
use gpui::{Context, FontId, FontStyle, FontWeight, TextSystem, px};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use yebisu_check::{
    event::Event,
    result::{Build, Environment},
};

#[cfg(target_os = "ios")]
use super::auto_native as native;
#[cfg(not(target_os = "ios"))]
mod native {
    /// What the host tests see in place of UIKit.
    pub(super) fn model() -> String {
        String::new()
    }
    pub(super) fn os() -> String {
        String::new()
    }
    pub(super) fn bundle_id() -> Option<String> {
        None
    }
    pub(super) fn bundle_path() -> Option<std::path::PathBuf> {
        None
    }
}

/// Every check without an argument.
const NAMES: &[&str] = &[
    // keep-sorted start
    "build",
    "bundle_files",
    "bundle_id",
    "device",
    "fonts",
    "hosts_file",
    "log",
    "settings_file",
    "settings_round_trip",
    // keep-sorted end
];
const LOG_HAS: &str = "log_has:";
const LOG_LACKS: &str = "log_lacks:";
const OPTION: &str = "option:";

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
/// The log's writer is a thread of its own; a code is in the file well within
/// this time.
const LOG_WAIT: Duration = Duration::from_millis(1500);

/// Whether a check passed, and what it saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) ok: bool,
    pub(super) detail: String,
}

impl Outcome {
    fn new(ok: bool, detail: impl Into<String>) -> Self {
        Self {
            ok,
            detail: detail.into(),
        }
    }
    fn of(result: Result<String>) -> Self {
        match result {
            Ok(detail) => Self::new(true, detail),
            Err(error) => Self::new(false, error.to_string()),
        }
    }
}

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
    Build {
        commit: COMMIT.unwrap_or("unknown").to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        model: native::model(),
        os: native::os(),
        environment: environment(),
    }
}

/// A check by its name in the catalog.
#[derive(Debug)]
enum Named<'a> {
    Plain,
    Log { code: &'a str, wanted: bool },
    Option { option: &'a str, wanted: &'a str },
}

/// Refuses a name no check has: that is a mistake of the catalog, not a
/// failed check.
fn named(name: &str) -> Result<Named<'_>> {
    if NAMES.contains(&name) {
        return Ok(Named::Plain);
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
    if !crate::diagnostics::is_code(code) {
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
        Named::Option { option, wanted } => {
            let (option, wanted) = (option.to_owned(), wanted.to_owned());
            let shown = app.settings_values();
            let root = state_dir()?;
            later(label, cx, move || {
                Outcome::of(option_is(&root, &shown, &option, &wanted))
            });
        }
        Named::Log { code, wanted } => {
            log_code(label, log_path()?, code.to_owned(), wanted, cx);
        }
        Named::Plain => plain(app, label, cx)?,
    }
    Ok(())
}

fn plain(app: &Smoke, label: Label, cx: &mut Context<Smoke>) -> Result<()> {
    match label.name.as_str() {
        "build" => label.record(commit(COMMIT)),
        "device" => label.record(device(&build())),
        "bundle_id" => label.record(bundle_id(native::bundle_id().as_deref())),
        "fonts" => {
            // The system lists its fonts slowly, as the font page knows.
            let system = cx.text_system().clone();
            let shown = app.terminal.font.family.clone();
            later(label, cx, move || fonts(&shown, &system));
        }
        "bundle_files" => later(label, cx, || match native::bundle_path() {
            Some(bundle) => bundle_files(&bundle),
            None => Outcome::new(false, "no app bundle"),
        }),
        "hosts_file" => {
            let root = state_dir()?;
            let listed = app.setup.hosts.clone();
            later(label, cx, move || Outcome::of(hosts_file(&root, &listed)));
        }
        "settings_file" => {
            let root = state_dir()?;
            let saved = app.settings.as_ref().is_some_and(|host| host.ready());
            let shown = app.settings_values();
            later(label, cx, move || {
                Outcome::of(settings_file(&root, &shown, saved))
            });
        }
        "settings_round_trip" => {
            later(label, cx, || Outcome::of(round_trip(&std::env::temp_dir())));
        }
        "log" => {
            let path = log_path()?;
            later(label, cx, move || {
                Outcome::of(log(&path, std::process::id()))
            });
        }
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
    fn record(self, outcome: Outcome) {
        if self.turn.over() {
            return;
        }
        super::tap::record(|| Event::Auto {
            name: self.name,
            ok: outcome.ok,
            detail: outcome.detail,
        });
    }
}

/// Runs a check that reads files or asks the system for long off the UI
/// thread.
fn later(label: Label, cx: &mut Context<Smoke>, check: impl FnOnce() -> Outcome + Send + 'static) {
    cx.background_executor()
        .spawn(async move { label.record(check()) })
        .detach();
}

fn commit(commit: Option<&str>) -> Outcome {
    let Some(commit) = commit else {
        return Outcome::new(false, "the build does not know its commit");
    };
    let known = commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit());
    Outcome::new(known, commit)
}

fn device(build: &Build) -> Outcome {
    let real = matches!(build.environment, Environment::Device | Environment::Mac);
    let known = !build.model.is_empty() && !build.os.is_empty();
    Outcome::new(real && known, format!("{} · {}", build.model, build.os))
}

fn bundle_id(found: Option<&str>) -> Outcome {
    Outcome::new(found == Some(BUNDLE_ID), found.unwrap_or("none"))
}

fn bundle_files(bundle: &Path) -> Outcome {
    let missing: Vec<&str> = BUNDLED
        .iter()
        .copied()
        .filter(|file| !bundle.join(file).is_file())
        .collect();
    if missing.is_empty() {
        Outcome::new(true, format!("{} files", BUNDLED.len()))
    } else {
        Outcome::new(false, format!("missing {}", missing.join(", ")))
    }
}

/// The bundled family is registered with four faces of its own, and each
/// draws the symbols and letters a terminal needs.
fn fonts(shown: &str, system: &TextSystem) -> Outcome {
    let family = crate::settings_pages::fonts::TERMINAL_FAMILY;
    if !system.all_font_names().iter().any(|name| name == family) {
        return Outcome::new(false, format!("{family} is not registered"));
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
            return Outcome::new(
                false,
                format!("{weight:?} {style:?} has no U+{:04X}", u32::from(*glyph)),
            );
        }
        if faces.contains(&id) {
            return Outcome::new(false, format!("{weight:?} {style:?} is another face"));
        }
        faces.push(id);
    }
    Outcome::new(true, format!("4 faces; the terminal uses {shown}"))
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

/// One line of the diagnostics log.
struct Line {
    code: String,
    time: f64,
    pid: u64,
}

/// The fields of docs/logging.md.
const LOG_FIELDS: [&str; 4] = ["event", "time", "pid", "ms"];

/// Whether a code can be one an older build wrote: the file outlives builds.
fn is_static_code(code: &str) -> bool {
    (1..=40).contains(&code.len())
        && code
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// Reads the log's lines, those of the rotated file first, and refuses any
/// other field and, from the process `pid`, any code this build does not
/// list, so no typed, received or copied text can hide in it.
fn log_lines(path: &Path, own: u32) -> Result<Vec<Line>> {
    // The current file first: one that is rotated in between is then read
    // twice and not missed.
    let current = std::fs::read_to_string(path);
    let rotated = match std::fs::read_to_string(crate::diagnostics::rotated(path)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        rotated => rotated?,
    };
    let current = match current {
        // In the moment of the rotation there is no current one.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !rotated.is_empty() => {
            String::new()
        }
        current => current?,
    };
    let mut lines = Vec::new();
    for (index, text) in rotated.lines().chain(current.lines()).enumerate() {
        let line: Value = serde_json::from_str(text).map_err(yebisu_check::Error::from)?;
        let documented = line.as_object().is_some_and(|line| {
            line.keys()
                .all(|field| LOG_FIELDS.contains(&field.as_str()))
        });
        let (true, Some(code), Some(time), Some(pid)) = (
            documented,
            line["event"].as_str(),
            line["time"].as_f64(),
            line["pid"].as_u64(),
        ) else {
            return refuse(format!("line {} has other fields", index + 1));
        };
        let known = if pid == u64::from(own) {
            crate::diagnostics::is_code(code)
        } else {
            is_static_code(code)
        };
        if !known {
            return refuse(format!("line {} has an unknown code", index + 1));
        }
        lines.push(Line {
            code: code.to_owned(),
            time,
            pid,
        });
    }
    Ok(lines)
}

/// The log holds this launch's start and its window, and static codes only.
fn log(path: &Path, pid: u32) -> Result<String> {
    let lines = log_lines(path, pid)?;
    let own: Vec<&Line> = lines
        .iter()
        .filter(|line| line.pid == u64::from(pid))
        .collect();
    for code in ["startup", "window_opened"] {
        if !own.iter().any(|line| line.code == code) {
            return refuse(format!("no {code} of this launch"));
        }
    }
    if own.iter().any(|line| line.code == "panic") {
        return refuse("this launch recorded a panic");
    }
    Ok(format!(
        "{} lines, {} of this launch",
        lines.len(),
        own.len()
    ))
}

/// Codes this process logged since `since`.
fn codes_since(path: &Path, pid: u32, since: SystemTime) -> Result<Vec<String>> {
    let since = since
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    Ok(log_lines(path, pid)?
        .into_iter()
        .filter(|line| line.pid == u64::from(pid) && line.time >= since)
        .map(|line| line.code)
        .collect())
}

/// Looks for `code` until it is there or the writer had its time. A code that
/// must be missing is judged only at the end.
fn log_code(label: Label, path: PathBuf, code: String, wanted: bool, cx: &mut Context<Smoke>) {
    let since = label.turn.since;
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            let end = Instant::now() + LOG_WAIT;
            loop {
                let found = codes_since(&path, std::process::id(), since)
                    .map(|codes| codes.contains(&code));
                match found {
                    Ok(true) => {
                        return label.record(Outcome::new(wanted, format!("{code} is there")));
                    }
                    Ok(false) if Instant::now() >= end => {
                        return label.record(Outcome::new(!wanted, format!("{code} is not there")));
                    }
                    Err(error) if Instant::now() >= end => {
                        return label.record(Outcome::new(false, error.to_string()));
                    }
                    _ => executor.timer(Duration::from_millis(100)).await,
                }
            }
        })
        .detach();
}

fn state_dir() -> Result<PathBuf> {
    sheprd_client::local_path::state_dir()
        .ok_or_else(|| Error::DeviceCheck("no state directory".into()))
}

fn log_path() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or(Error::LogHome)?;
    Ok(PathBuf::from(home).join(crate::diagnostics::LOG_LOCATION.trim()))
}

#[cfg(test)]
#[path = "auto_tests.rs"]
mod tests;

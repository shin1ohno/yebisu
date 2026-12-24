//! What the app does itself for a gesture: opening a practice host, setting
//! an option, filling the pasteboard, running a check. Everything a practice
//! host does belongs to `practice`.
//!
//! The owner's hosts and settings are only borrowed. A practice host is an
//! entry of the list in memory, never of the saved hosts' file; the options
//! are given back when the session ends or the app starts without it.
use super::practice;
use crate::{
    Error, Result,
    app::Smoke,
    settings::{Values, input_options::FIELDS},
    shell::HerdrKind,
    terminal_view::TerminalView,
};
use gpui::{ClipboardItem, Context, Image, ImageFormat};
use serde_json::Value;
use std::{collections::BTreeSet, time::SystemTime};
use yebisu_check::{catalog::Act, event::Event};

/// The largest side of a generated image.
const MAX_SIDE: u32 = 8192;

/// The Herdr a practice host speaks, from its name (`h1`, `h1b`, `h2`, `h2b`).
fn kind(host: &str) -> Result<HerdrKind> {
    if host.starts_with("h1") {
        Ok(HerdrKind::Herdr1)
    } else if host.starts_with("h2") {
        Ok(HerdrKind::Herdr2)
    } else {
        Err(Error::DeviceCheck(format!("no practice host {host}")))
    }
}

/// Does `act`, or says why it cannot. An act of a practice host that came
/// back here is one the host does not know.
/// `since` is when the running gesture began.
pub(super) fn perform(
    app: &mut Smoke,
    act: &Act,
    since: SystemTime,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    match act {
        Act::Open { host } => open(app, host, cx),
        Act::Set { option, value } => {
            let mut values = app.settings_values();
            set(&mut values, option, value)?;
            app.apply_settings(values.clone(), cx);
            if app.settings_values() == values {
                Ok(())
            } else {
                Err(Error::DeviceCheck(format!("{option} was not applied")))
            }
        }
        Act::CopyText { text } => {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            Ok(())
        }
        Act::CopyImage { width, height } => copy_image(*width, *height, cx),
        Act::Auto { name } => super::auto::start(app, name, since, cx),
        other => Err(Error::DeviceCheck(format!("no host did {}", name(other)))),
    }
}

/// The act as the catalog names it, without its arguments.
pub(super) fn name(act: &Act) -> String {
    serde_json::to_value(act)
        .ok()
        .and_then(|value| value["do"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Shows the host the way a tap on its row and Reconnect do, but dials it
/// alone: Reconnect would also dial the owner's own hosts.
fn open(app: &mut Smoke, host: &str, cx: &mut Context<Smoke>) -> Result<()> {
    let kind = kind(host)?;
    let address = practice::address(host);
    list(app, &address);
    app.shell.hosts_sheet.close();
    let connected = app
        .terminal_for(&address, kind)
        .is_some_and(|view| view.live.connected);
    app.select_host_kind(&address, kind);
    if !connected {
        app.reset_redials();
        app.start_host_connection(address, cx);
    }
    cx.notify();
    Ok(())
}

/// Whether the host opened last is on the screen, or has said why not.
pub(super) fn shown(app: &Smoke, host: &str) -> bool {
    let live = &app.terminal.live;
    app.terminal.open
        && app.terminal.reconnect.target == practice::address(host)
        && (live.connected && live.surface.is_some() || live.version_mismatch.get().is_some())
}

/// Puts a practice host into the host list, in memory. A reload of the saved
/// hosts drops it, so every poll asks again.
pub(super) fn list(app: &mut Smoke, address: &str) {
    if !app.setup.hosts.iter().any(|saved| saved == address) {
        app.setup.hosts.push(address.to_owned());
    }
}

/// The host the owner looks at, unless it is a practice host.
pub(super) fn owners_view(app: &Smoke) -> Option<(String, HerdrKind)> {
    let target = &app.terminal.reconnect.target;
    (app.terminal.open && practice::name(target).is_none())
        .then(|| (target.clone(), app.terminal.herdr_kind()))
}

/// Takes the practice hosts out of the app again and shows the owner's host
/// that was on the screen before, or the host list.
pub(super) fn leave(
    app: &mut Smoke,
    owners: Option<&(String, HerdrKind)>,
    cx: &mut Context<Smoke>,
) {
    app.setup
        .hosts
        .retain(|host| practice::name(host).is_none());
    app.input_transition(|app| {
        if practice::name(&app.terminal.reconnect.target).is_some() {
            app.handoff.cancel();
            app.handoff.selection = None;
            app.terminal.input.detach();
            let mut next = TerminalView::default();
            app.carry_terminal_settings(&mut next);
            // The old view's link ends with it.
            app.terminal = next;
            app.board.selection = app.board.selection.wrapping_add(1);
        }
        app.board
            .hidden
            .retain(|host, _| practice::name(host).is_none());
        app.board
            .hidden_core
            .retain(|host, _| practice::name(host).is_none());
        if let Some((host, kind)) = owners
            && !app.terminal.open
            && app.terminal_for(host, *kind).is_some()
        {
            app.select_host_kind(host, *kind);
        }
    });
    cx.notify();
}

/// Gives the owner's settings back, through the same path a change takes.
pub(super) fn restore(app: &mut Smoke, values: &Values, cx: &mut Context<Smoke>) {
    app.notifications.policy = values.notifications.clone();
    app.apply_settings(values.clone(), cx);
}

/// Sets one option by its name in the settings file, to a value as the file
/// writes it.
pub(super) fn set(values: &mut Values, option: &str, value: &Value) -> Result<()> {
    let refuse = || Error::DeviceCheck(format!("{option} cannot be {value}"));
    let flag = || value.as_bool().ok_or_else(refuse);
    match option {
        "board_hidden" => values.board_hidden = flag()?,
        "compact" => values.compact = flag()?,
        "copy_on_select" => values.copy_on_select = flag()?,
        "drag_select" => values.drag_select = flag()?,
        "terminal_priority" => values.terminal_priority = flag()?,
        "terminal_font_size" => {
            values.font.size = match value {
                Value::Null => None,
                size => Some(size.as_f64().ok_or_else(refuse)? as f32),
            }
        }
        "terminal_font_family" => {
            values.font.family = value.as_str().ok_or_else(refuse)?.to_owned();
        }
        "text_scale_percent" => {
            values.text_scale = value
                .as_u64()
                .and_then(crate::text_scale::TextScale::from_percent)
                .ok_or_else(refuse)?;
        }
        "theme" => {
            let key = value.as_str().ok_or_else(refuse)?;
            values.theme = crate::theme_picker::Palette::from_key(key).map_err(|_| refuse())?;
        }
        _ => {
            let field = FIELDS
                .iter()
                .find(|field| field.key == option)
                .ok_or_else(|| Error::DeviceCheck(format!("no option {option}")))?;
            let on = match value.as_str() {
                Some(name) if name == field.on => true,
                Some(name) if name == field.off => false,
                _ => return Err(refuse()),
            };
            (field.set)(values, on);
        }
    }
    values.font.validate()
}

/// An option's value as [`set`] takes it.
pub(super) fn get(values: &Values, option: &str) -> Option<Value> {
    Some(match option {
        "board_hidden" => values.board_hidden.into(),
        "compact" => values.compact.into(),
        "copy_on_select" => values.copy_on_select.into(),
        "drag_select" => values.drag_select.into(),
        "terminal_priority" => values.terminal_priority.into(),
        "terminal_font_size" => values.font.size.into(),
        "terminal_font_family" => values.font.family.clone().into(),
        "text_scale_percent" => values.text_scale.percent().into(),
        "theme" => values.theme.key().into(),
        _ => {
            let field = FIELDS.iter().find(|field| field.key == option)?;
            let on = (field.get)(values);
            if on { field.on } else { field.off }.into()
        }
    })
}

/// Gives the options a gesture set their values from `owner` again. What the
/// owner changed by hand meanwhile stays until the session ends.
pub(super) fn revert(
    app: &mut Smoke,
    options: &BTreeSet<String>,
    owner: &Values,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    let mut values = app.settings_values();
    for option in options {
        if let Some(value) = get(owner, option) {
            set(&mut values, option, &value)?;
        }
    }
    app.apply_settings(values, cx);
    Ok(())
}

/// Encodes the image off the UI thread; the pasteboard itself is UIKit's.
fn copy_image(width: u32, height: u32, cx: &mut Context<Smoke>) -> Result<()> {
    if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
        return Err(Error::DeviceCheck(format!("no image {width} x {height}")));
    }
    let work = cx
        .background_executor()
        .spawn(async move { encode(width, height) });
    cx.spawn(async move |weak, cx| {
        let encoded = work.await;
        let _ = weak.update(cx, |_, cx| match encoded {
            Ok(bytes) => {
                let image = Image::from_bytes(ImageFormat::Png, bytes);
                cx.write_to_clipboard(ClipboardItem::new_image(&image));
            }
            Err(error) => super::tap::record(|| Event::Auto {
                name: "copy_image".into(),
                ok: false,
                detail: error.to_string(),
            }),
        });
    })
    .detach();
    Ok(())
}

/// Stripes of three colours, so a picture that arrives turned, cut or empty
/// looks wrong.
pub(super) fn encode(width: u32, height: u32) -> Result<Vec<u8>> {
    let pixels = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb(match (x * 3 / width, y * 2 / height) {
            (0, _) => [0xbf, 0x61, 0x6a],
            (1, 0) => [0xeb, 0xcb, 0x8b],
            (1, _) => [0x2e, 0x34, 0x40],
            _ => [0x88, 0xc0, 0xd0],
        })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    pixels
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| Error::DeviceCheck(format!("no picture: {error}")))?;
    Ok(bytes.into_inner())
}

#[cfg(test)]
#[path = "acts_tests.rs"]
mod tests;

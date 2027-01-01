//! Texts that the app puts into its own fields, and a printed text that it selects,
//! for a gesture that begins behind that. A field gets its text through the same
//! input handler that UIKit calls, so it stands there as a typed and confirmed one.
//! All of it is recorded as the synthetic key `run`, never as the hand's.
use super::{
    acts::{Copying, Turn},
    acts_run::{said, window},
    practice, recorder,
};
use crate::{Error, Result, app::Smoke, handoff::Selection};
use gpui::{AnyWindowHandle, App, Context, Keystroke, Modifiers, Window};
use std::{
    sync::{Arc, mpsc::sync_channel},
    time::Duration,
};
use yebisu_check::catalog::Fillable;

/// A field takes text once it was painted with the focus.
const AGAIN: Duration = Duration::from_millis(33);
/// The longest wait for that; the runner itself gives up after 20 s.
const TRIES: usize = 120;

fn name(field: Fillable) -> &'static str {
    match field {
        Fillable::Find => "fill_find",
        Fillable::Palette => "fill_palette",
        Fillable::FormHost => "fill_form_host",
        Fillable::FormName => "fill_form_name",
        Fillable::FormSshOptions => "fill_form_ssh_options",
    }
}

/// What the field holds, or why there is none.
fn held(app: &Smoke, field: Fillable, cx: &App) -> Result<String> {
    let sheet = &app.shell.hosts_sheet;
    let form = || sheet.add.as_ref().map(|_| app.setup_input.text.clone());
    let held = match field {
        Fillable::Find => app.find.as_ref().map(|bar| {
            let field = bar.field.read(cx);
            field.input.text.clone()
        }),
        Fillable::Palette => app.actions.palette.session.as_ref().map(|session| {
            let field = session.field.read(cx);
            field.input.text.clone()
        }),
        Fillable::FormHost => form(),
        Fillable::FormName => sheet.named(cx),
        Fillable::FormSshOptions => sheet.optioned(cx),
    };
    held.ok_or_else(|| Error::DeviceCheck(format!("no field is open for {}", name(field))))
}

fn focus(app: &Smoke, field: Fillable, window: &mut Window, cx: &mut Context<Smoke>) -> bool {
    let sheet = &app.shell.hosts_sheet;
    let handle = match field {
        Fillable::Find => app
            .find
            .as_ref()
            .map(|bar| bar.field.read(cx).focus.clone()),
        Fillable::Palette => {
            let session = app.actions.palette.session.as_ref();
            session.map(|session| session.field.read(cx).focus.clone())
        }
        Fillable::FormHost => Some(app.active_focus().clone()),
        Fillable::FormName => sheet.name_focus(cx),
        Fillable::FormSshOptions => sheet.options_focus(cx),
    };
    handle.is_some_and(|handle| {
        let had = handle.is_focused(window);
        handle.focus(window, cx);
        had
    })
}

/// The text that is meant: `@x1` is the address of the prepared host, which only the
/// app knows.
fn meant(text: &str) -> Result<String> {
    let Some(name) = text.strip_prefix('@') else {
        recorder::shows(text);
        return Ok(text.to_owned());
    };
    super::prepared::address(name)
        .ok_or_else(|| Error::DeviceCheck(format!("no prepared host {name}")))
}

/// Puts `text` into `field`. The answer comes once the field holds it.
pub(super) fn fill(
    field: Fillable,
    text: &str,
    turn: &Turn,
    cx: &mut Context<Smoke>,
) -> Result<Copying> {
    let text = meant(text)?;
    let (sender, filled) = sync_channel(1);
    let turn = turn.clone();
    said(name(field));
    cx.spawn(async move |weak, cx| {
        for _ in 0..TRIES {
            let step = cx.update(|cx| {
                if turn.over() {
                    return None;
                }
                let held = weak.read_with(cx, |app, cx| held(app, field, cx));
                let held = match held.map_err(|error| Error::DeviceCheck(error.to_string())) {
                    Ok(Ok(held)) => held,
                    Ok(Err(error)) | Err(error) => return Some(Err(error)),
                };
                if held == text {
                    return Some(Ok(()));
                }
                let handle = window(cx)?;
                let ready = handle
                    .update(cx, |app, window, cx| focus(app, field, window, cx))
                    .unwrap_or(false);
                if ready {
                    put(handle.into(), &text, !held.is_empty(), cx);
                }
                None
            });
            if let Some(done) = step {
                let _ = sender.try_send(done);
                return;
            }
            if turn.over() {
                return;
            }
            cx.background_executor().timer(AGAIN).await;
        }
        let why = format!("{} did not take its text", name(field));
        let _ = sender.try_send(Err(Error::DeviceCheck(why)));
    })
    .detach();
    Ok(filled)
}

/// Replaces what the focused field holds.
fn put(window: AnyWindowHandle, text: &str, replace: bool, cx: &mut App) {
    let all = Keystroke {
        modifiers: Modifiers::command(),
        key: "a".into(),
        key_char: None,
    };
    let typed = Keystroke {
        modifiers: Modifiers::default(),
        key: "fill".into(),
        key_char: Some(text.to_owned()),
    };
    let keys = replace.then_some(all).into_iter().chain([typed]);
    for key in keys {
        let _ = window.update(cx, |_, window, cx| {
            recorder::by_the_app(|| {
                window.dispatch_keystroke(key, cx);
            });
        });
    }
}

/// Selects all of `text` on the host in front, as a pointer that was let go does.
pub(super) fn select(
    app: &mut Smoke,
    host: &str,
    text: &str,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    let here = app.terminal.open && app.terminal.reconnect.target == practice::address(host);
    let cells = recorder::cells_of(text).filter(|_| here);
    let (anchor, end) =
        cells.ok_or_else(|| Error::DeviceCheck(format!("{host} does not show that text")))?;
    app.input_transition(|app| {
        app.sync_handoff();
        app.handoff.cancel();
        app.handoff.passive_highlight = false;
        app.handoff.tap_to_type = false;
        app.terminal.input.detach();
        let Some(surface) = &app.terminal.live.surface else {
            return;
        };
        let popup = surface.popup.as_ref().map(|popup| &popup.frame);
        let frame = popup.unwrap_or(&surface.frame);
        app.handoff.touch_owner = None;
        app.handoff.selection = Some(Selection {
            frame: Arc::new(frame.clone()),
            anchor,
            end,
            dragging: true,
        });
    });
    app.selection_up(window, cx);
    let selected = app.handoff.selection.as_ref();
    if selected.is_none_or(|selection| selection.dragging) {
        return Err(Error::DeviceCheck("nothing was selected".into()));
    }
    Ok(())
}

/// Polls a card has to stand for: output that was still on its way takes it back.
const STANDS: usize = 6;

/// Shows the card of the practice address on the screen, as a hold and a lift do.
/// The answer comes once it stands.
pub(super) fn link_card(after_ms: u64, turn: &Turn, cx: &mut Context<Smoke>) -> Copying {
    let (sender, shown) = sync_channel(1);
    let turn = turn.clone();
    cx.spawn(async move |_, cx| {
        if after_ms > 0 {
            let wait = Duration::from_millis(after_ms);
            cx.background_executor().timer(wait).await;
        }
        if !turn.over() {
            said("link_card");
        }
        let mut stood = 0;
        for _ in 0..TRIES {
            if turn.over() {
                return;
            }
            let there = cx.update(|cx| {
                let window = window(cx)?;
                let show = |app: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>| {
                    show_card(app, window, cx)
                };
                window.update(cx, show).ok()
            });
            stood = if there == Some(true) { stood + 1 } else { 0 };
            if stood > STANDS {
                let _ = sender.try_send(Ok(()));
                return;
            }
            cx.background_executor().timer(AGAIN).await;
        }
        let why = "no practice address on the screen shows its card";
        let _ = sender.try_send(Err(Error::DeviceCheck(why.into())));
    })
    .detach();
    shown
}

/// Whether the card is there; if not, it comes up now.
fn show_card(app: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>) -> bool {
    if app.terminal.url_actions.card.is_some() {
        return true;
    }
    app.dismiss_edit_menu(window);
    if let Some(at) = recorder::place_of_address() {
        app.url_card_long_press(at, window, cx);
        app.url_card_release(window, cx);
    }
    false
}

#[cfg(test)]
#[path = "acts_fill_tests.rs"]
mod tests;

//! GPUI's key events as the core names them, and the core's items as the
//! wire names them.
use gpui::{KeyDownEvent, Keystroke, Modifiers};
use sheprd_client::protocol::{ClientKeyKind, ClientPaneInputEvent};
use yebisu_input::{Mods, Phase, Stroke};

pub(crate) fn mods(modifiers: Modifiers) -> Mods {
    [
        (modifiers.shift, Mods::SHIFT),
        (modifiers.control, Mods::CONTROL),
        (modifiers.alt, Mods::ALT),
        (modifiers.platform, Mods::COMMAND),
        (modifiers.function, Mods::FUNCTION),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(Mods::NONE, |all, (_, mods)| all.with(mods))
}

pub(crate) fn stroke(keystroke: &Keystroke) -> Stroke {
    Stroke {
        key: keystroke.key.clone(),
        mods: mods(keystroke.modifiers),
        text: keystroke.key_char.clone(),
    }
}

pub(crate) fn keystroke(stroke: &Stroke) -> Keystroke {
    Keystroke {
        key: stroke.key.clone(),
        modifiers: Modifiers {
            shift: stroke.mods.has(Mods::SHIFT),
            control: stroke.mods.has(Mods::CONTROL),
            alt: stroke.mods.has(Mods::ALT),
            platform: stroke.mods.has(Mods::COMMAND),
            function: stroke.mods.has(Mods::FUNCTION),
        },
        key_char: stroke.text.clone(),
    }
}

/// A key as Herdr takes it; `None` for one no terminal knows. `tracked`: the
/// program asked for releases, so the host keeps the press until its own.
pub(crate) fn key(stroke: &Stroke, phase: Phase, tracked: bool) -> Option<ClientPaneInputEvent> {
    let event = KeyDownEvent {
        keystroke: keystroke(stroke),
        is_held: phase == Phase::Repeat,
        prefer_character_input: false,
    };
    // The core sends a character with Option as a key only where Option
    // means Alt; elsewhere its text was sent.
    let Some(mut event) = crate::terminal::key_input(&event, true) else {
        // A dead key that UIKit did not get has no text but its own name.
        let accent = stroke.text.is_none() && stroke.key.chars().count() == 1;
        let typed = accent && phase != Phase::Release && stroke.mods.is_empty();
        return typed.then(|| ClientPaneInputEvent::TextCommit(stroke.key.clone()));
    };
    if let ClientPaneInputEvent::Key {
        kind,
        tracks_release,
        ..
    } = &mut event
    {
        *tracks_release = tracked;
        if phase == Phase::Release {
            *kind = ClientKeyKind::Release;
        }
    }
    Some(event)
}

/// The key that a lone C0 letter stands for: a software keyboard's or a
/// dictation's Control-A arrives as U+0001. Return, Tab and Backspace come
/// as key presses of their own.
pub(crate) fn control_letter(text: &str) -> Option<Stroke> {
    let mut chars = text.chars();
    let (Some(char @ '\u{1}'..='\u{1a}'), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if matches!(char, '\u{8}' | '\t' | '\n' | '\r') {
        return None;
    }
    let letter = char::from_u32(u32::from(char) + 0x60)?;
    Some(Stroke::new(&letter.to_string(), Mods::CONTROL))
}

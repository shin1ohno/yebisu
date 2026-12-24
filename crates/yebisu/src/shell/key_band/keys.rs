//! The keys over the software keyboard (#229, #276 layout D). The list and
//! today's places are `yebisu_parity::key_rows::catalog`; this build adds
//! nothing to them, so the app, the file and the browser demo agree.
//!
//! The QA identifier is `key-band-<name>` on the compact row and
//! `key-bar-<name>` on the accessory row and the bar.
#[cfg(test)]
pub(crate) use yebisu_parity::key_rows::catalog::{ALL, ARROWS_NAME, MORE_NAME, by_id, id, id_of};
pub(crate) use yebisu_parity::key_rows::{Mods, catalog::Action};

/// GPUI's modifiers as the key bar's rules name them, and back.
pub(crate) fn mods(modifiers: gpui::Modifiers) -> Mods {
    Mods {
        ctrl: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
        cmd: modifiers.platform,
    }
}

pub(crate) fn modifiers(mods: Mods) -> gpui::Modifiers {
    gpui::Modifiers {
        control: mods.ctrl,
        alt: mods.alt,
        shift: mods.shift,
        platform: mods.cmd,
        ..gpui::Modifiers::default()
    }
}

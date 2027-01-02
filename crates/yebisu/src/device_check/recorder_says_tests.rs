//! What iPadOS and UIKit say by themselves, for the scripted hand (`hand_tests`): no
//! Linux test hears it from them.
#[cfg(not(target_os = "ios"))]
use super::native::{NativeKey, Sample, pretend};
use super::{
    observer::{self, On},
    system,
};
#[cfg(not(target_os = "ios"))]
use yebisu_check::event::Size;
use yebisu_check::event::{KeyPhase, Pointer, Rect, TouchPhase};

/// Its protected files closed, some ten seconds after a lock, or are open again.
pub(crate) fn locked(locked: bool) {
    system::locked(locked);
}

/// Its Wi-Fi has an address, or none.
pub(crate) fn wifi(on: bool) {
    system::network::tell(on.then(|| "en0".to_owned()).into_iter());
}

/// The owner took a picture of the screen.
pub(crate) fn screenshot() {
    system::screenshot();
}

/// iPadOS put an image on the pasteboard, and nothing else.
#[cfg(not(target_os = "ios"))]
pub(crate) fn copied_an_image() {
    super::rig::copied(&["com.apple.uikit.image", "public.png"]);
}
#[cfg(target_os = "ios")]
pub(crate) const fn copied_an_image() {}

/// The same with a text, which yebisu did not copy.
#[cfg(not(target_os = "ios"))]
pub(crate) fn copied_a_text() {
    super::rig::copied(&["public.utf8-plain-text"]);
}
#[cfg(target_os = "ios")]
pub(crate) const fn copied_a_text() {}

/// UIKit's press behind the next key: where that lies on the keyboard, what it types, and
/// what it would without Shift.
pub(crate) fn presses(usage: u16, characters: &str, plain: &str) {
    observer::pressed(observer::Press {
        phase: KeyPhase::Down,
        usage,
        characters: characters.into(),
        plain: plain.into(),
    });
}

/// What touches the glass from now on.
pub(crate) fn touches_with(pointer: Pointer) {
    observer::touched(On::Window, TouchPhase::Began, pointer, (0.0, 0.0));
}

/// The size of the iPad's screen, in points.
#[cfg(not(target_os = "ios"))]
pub(crate) fn screen(w: f32, h: f32) {
    pretend::uikit(Some(Sample {
        screen: Some(Size { w, h }),
        ..Sample::default()
    }));
}
#[cfg(target_os = "ios")]
pub(crate) const fn screen(_: f32, _: f32) {}

/// UIKit's row above its keyboard, with these keys from left to right; `None` takes it
/// away.
#[cfg(not(target_os = "ios"))]
pub(crate) fn key_row(row: Option<(Rect, &[&str])>) {
    pretend::uikit(row.map(|(row, names)| {
        let wide = row.w / names.len().max(1) as f32;
        let keys = names.iter().zip(0_u8..).map(|(name, at)| NativeKey {
            id: format!("key-bar-{name}"),
            place: Rect {
                x: row.x + wide * f32::from(at),
                w: wide,
                ..row
            },
            ..NativeKey::default()
        });
        Sample {
            key_row: Some((row, keys.collect())),
            ..Sample::default()
        }
    }));
}

/// On iPadOS the row is UIKit's own. These tests only compile there.
#[cfg(target_os = "ios")]
pub(crate) const fn key_row(_: Option<(Rect, &[&str])>) {}

/// A contact on that row, which GPUI never hears of.
pub(crate) fn on_the_row(phase: TouchPhase, at: (f32, f32)) {
    observer::touched(On::KeyRow, phase, Pointer::Finger, at);
}

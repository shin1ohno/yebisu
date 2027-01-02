//! iPadOS's Reduce Motion for GPUI: with it, what slides jumps to its place
//! instead. GPUI has the switch (`App::reduce_motion`) and never reads the
//! system's, so yebisu passes it on: at once when it comes to the front, and
//! every second, because Settings beside yebisu in Split View changes it
//! without either app leaving the front.
#![allow(
    unsafe_code,
    reason = "calls UIKit's UIAccessibilityIsReduceMotionEnabled, a C function"
)]
use gpui::{App, AppLifecyclePhase};

/// Reads the system's setting when `phase` brings the app to the front.
pub(crate) fn reduce_motion_at(phase: AppLifecyclePhase, cx: &mut App) {
    if matches!(
        phase,
        AppLifecyclePhase::Active | AppLifecyclePhase::Foreground
    ) {
        follow_reduce_motion(cx);
    }
}

/// Passes the system's setting on. GPUI draws again only when it changed.
pub(crate) fn follow_reduce_motion(cx: &mut App) {
    if let Some(reduce) = system() {
        cx.set_reduce_motion(reduce);
    }
}

/// The system's setting; `None` where there is none to follow.
#[cfg(all(target_os = "ios", not(test)))]
fn system() -> Option<bool> {
    #[link(name = "UIKit", kind = "framework")]
    unsafe extern "C" {
        fn UIAccessibilityIsReduceMotionEnabled() -> objc2::runtime::Bool;
    }
    // SAFETY: the function takes nothing and returns a BOOL. UIKit wants the
    // main thread, which is where GPUI runs every `App` update.
    Some(unsafe { UIAccessibilityIsReduceMotionEnabled() }.as_bool())
}

#[cfg(all(not(target_os = "ios"), not(test)))]
fn system() -> Option<bool> {
    None
}

#[cfg(test)]
thread_local! {
    pub(crate) static SYSTEM: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn system() -> Option<bool> {
    SYSTEM.get()
}

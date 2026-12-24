//! iPadOS's Reduce Motion for GPUI: with it, what slides jumps to its place
//! instead. GPUI has the switch (`App::reduce_motion`) and never reads the
//! system's, so yebisu passes it on whenever it comes to the front; Settings
//! and Control Center both leave the app first.
#![allow(
    unsafe_code,
    reason = "calls UIKit's UIAccessibilityIsReduceMotionEnabled, a C function"
)]
use gpui::{App, AppLifecyclePhase};

/// Reads the system's setting when `phase` brings the app to the front.
pub(crate) fn follow_reduce_motion(phase: AppLifecyclePhase, cx: &mut App) {
    if matches!(
        phase,
        AppLifecyclePhase::Active | AppLifecyclePhase::Foreground
    ) {
        cx.set_reduce_motion(system());
    }
}

#[cfg(all(target_os = "ios", not(test)))]
fn system() -> bool {
    #[link(name = "UIKit", kind = "framework")]
    unsafe extern "C" {
        fn UIAccessibilityIsReduceMotionEnabled() -> objc2::runtime::Bool;
    }
    // SAFETY: the function takes nothing and returns a BOOL. UIKit wants the
    // main thread, which is where GPUI delivers scene phases.
    unsafe { UIAccessibilityIsReduceMotionEnabled() }.as_bool()
}

#[cfg(all(not(target_os = "ios"), not(test)))]
fn system() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    pub(crate) static SYSTEM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn system() -> bool {
    SYSTEM.get()
}

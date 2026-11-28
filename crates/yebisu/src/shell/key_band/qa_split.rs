//! Simulator QA only (#276): split or merge the software keyboard, which
//! XCUITest cannot do (no hide-key menu; pinches and two-finger spreads do
//! not split; herdr-uikit `docs/keyboard-bar.md`). With
//! `YEBISU_QA_SPLIT_KEYBOARD`, 1.5 s after the keyboard first spans the
//! screen this calls UIKit's private `UIKeyboardImpl.activeInstance`
//! `setSplit:animated:`: `split` without animation (the frame notification
//! stays docked, 336 points tall, so the bottom inset stays), `split-animated`
//! as a finger's split (the frame turns Undocked, with no inset), and `merge`
//! without animation (docked again). The module is compiled for the Simulator only
//! (`key_band/mod.rs`), so no device build carries the class or selector
//! names; a forced split is not a device's split (its frames may differ).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{Context, Window};
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};

use super::bar::Placement;
use crate::app::Smoke;

static SCHEDULED: AtomicBool = AtomicBool::new(false);

/// The split the launch asks for, and whether animated; `None` without the
/// key or with another value.
fn requested() -> Option<(bool, bool)> {
    match std::env::var("YEBISU_QA_SPLIT_KEYBOARD").as_deref() {
        Ok("split") => Some((true, false)),
        Ok("split-animated") => Some((true, true)),
        Ok("merge") => Some((false, false)),
        _ => None,
    }
}

/// Schedules the requested split once the keyboard at `placement` spans the
/// screen; once per launch.
pub(super) fn force(placement: Placement, window: &Window, cx: &mut Context<Smoke>) {
    if !matches!(placement, Placement::Docked | Placement::Undocked) {
        return;
    }
    let Some((split, animated)) = requested() else {
        return;
    };
    if SCHEDULED.swap(true, Ordering::Relaxed) {
        return;
    }
    let timer = cx.background_executor().timer(Duration::from_millis(1500));
    cx.spawn_in(window, async move |_, _| {
        timer.await;
        set_split(split, animated);
    })
    .detach();
}

#[allow(unsafe_code, reason = "sends UIKit's private split selectors")]
fn set_split(split: bool, animated: bool) {
    let Some(class) = AnyClass::get(c"UIKeyboardImpl") else {
        tracing::warn!("qa split: no UIKeyboardImpl class");
        return;
    };
    // SAFETY: `activeInstance` is a class method returning the active
    // keyboard implementation or nil (iPadOS 27.2 Simulator, #276 probes).
    let keyboard: *mut AnyObject = unsafe { msg_send![class, activeInstance] };
    if keyboard.is_null() {
        tracing::warn!("qa split: no active keyboard");
        return;
    }
    // SAFETY: `setSplit:animated:` takes two BOOLs and returns void (the
    // method's type encoding read in the #276 probes).
    let _: () = unsafe { msg_send![keyboard, setSplit: split, animated: animated] };
    tracing::info!(split, animated, "qa split: keyboard split set");
}

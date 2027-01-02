//! What the surface needs of UIKit itself: its view, and UIKit's rectangle.
#![allow(
    unsafe_code,
    reason = "the layouts of CoreGraphics' structures, as UIKit takes them"
)]
use objc2::encode::{Encode, Encoding};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{ffi::c_void, ptr::NonNull};

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Point {
    pub(super) x: f64,
    pub(super) y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    pub(super) width: f64,
    pub(super) height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub(super) origin: Point,
    pub(super) size: Size,
}

// SAFETY: the layout of CGPoint on 64-bit iOS.
unsafe impl Encode for Point {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
// SAFETY: the layout of CGSize on 64-bit iOS.
unsafe impl Encode for Size {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
// SAFETY: the layout of CGRect on 64-bit iOS.
unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
}

impl Rect {
    /// Where a popover comes from: below the bar at the top.
    pub(super) fn top_middle(self) -> Self {
        Self {
            origin: Point {
                x: self.size.width / 2.0,
                y: 60.0,
            },
            size: Size {
                width: 1.0,
                height: 1.0,
            },
        }
    }
}

/// The UIKit view that GPUI draws this window in.
pub(super) fn view_of(window: &gpui::Window) -> Option<NonNull<c_void>> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::UiKit(handle) => Some(handle.ui_view),
        _ => None,
    }
}

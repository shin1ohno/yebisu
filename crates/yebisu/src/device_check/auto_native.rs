//! What only the system knows: the model, its version and the app's bundle.
#![allow(
    unsafe_code,
    reason = "UIDevice through objc2, and sysctlbyname for the model identifier"
)]
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSBundle, NSString};
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    path::PathBuf,
};

unsafe extern "C" {
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_size: *mut usize,
        new: *mut c_void,
        new_size: usize,
    ) -> c_int;
}

/// The model identifier, such as `iPad16,6`; `UIDevice` says only "iPad".
pub(super) fn model() -> String {
    if let Ok(simulated) = std::env::var("SIMULATOR_MODEL_IDENTIFIER") {
        return simulated;
    }
    let mut name = [0_u8; 64];
    let mut size = name.len();
    // SAFETY: the name is a C string, and `size` bounds what is written into
    // `name`, which outlives the call; nothing is set.
    let status = unsafe {
        sysctlbyname(
            c"hw.machine".as_ptr(),
            name.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return String::new();
    }
    CStr::from_bytes_until_nul(&name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The iPadOS version. Called on the main thread, as UIKit wants.
pub(super) fn os() -> String {
    // SAFETY: both are documented property getters without arguments; the
    // device object lives as long as the process.
    let version: Option<Retained<NSString>> = unsafe {
        let device: Option<Retained<AnyObject>> = msg_send![class!(UIDevice), currentDevice];
        let Some(device) = device else {
            return String::new();
        };
        msg_send![&*device, systemVersion]
    };
    version.map_or_else(String::new, |version| version.to_string())
}

pub(super) fn bundle_id() -> Option<String> {
    Some(NSBundle::mainBundle().bundleIdentifier()?.to_string())
}

pub(super) fn bundle_path() -> Option<PathBuf> {
    Some(PathBuf::from(
        NSBundle::mainBundle().bundlePath().to_string(),
    ))
}

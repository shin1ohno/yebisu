//! Keeps the store out of iCloud and Finder backups: without the key, which no
//! backup holds, its files would only take space there.
#![allow(unsafe_code)]

use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};
use std::path::Path;

/// The mark holds for everything in the folder. False when iPadOS refused.
pub(super) fn exclude(folder: &Path) -> bool {
    let Some(path) = folder.to_str() else {
        return false;
    };
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
    let yes = NSNumber::new_bool(true);
    // SAFETY: the key is an immutable constant of Foundation, and the value it
    // documents for this key is an NSNumber with a boolean, as given here.
    unsafe { url.setResourceValue_forKey_error(Some(&yes), NSURLIsExcludedFromBackupKey) }.is_ok()
}

//! What only the system knows: the model, its version, the app's bundle, when
//! this process began, what it takes of the memory, and the key item of this
//! installation. Everything is read; nothing is set or made.
#![allow(
    unsafe_code,
    reason = "UIDevice through objc2, sysctl and task_info of the own process, and the \
              Keychain's attributes, for which no crate of the app has a safe call"
)]
use super::auto::KeyItem;
use crate::{Error, Result};
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{
    NSBundle, NSData, NSDictionary, NSMutableDictionary, NSNumber, NSRect, NSString,
};
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecClass: &'static NSString;
    static kSecClassKey: &'static NSString;
    static kSecAttrKeyClass: &'static NSString;
    static kSecAttrKeyClassPrivate: &'static NSString;
    static kSecAttrApplicationTag: &'static NSString;
    static kSecAttrAccessGroup: &'static NSString;
    static kSecAttrTokenID: &'static NSString;
    static kSecAttrTokenIDSecureEnclave: &'static NSString;
    static kSecReturnAttributes: &'static NSString;
    static kSecReturnRef: &'static NSString;
    static kSecValueRef: &'static NSString;
    fn SecItemCopyMatching(query: *const NSDictionary, result: *mut *mut AnyObject) -> i32;
    fn SecKeyCopyPublicKey(key: *const AnyObject) -> *mut AnyObject;
    fn SecKeyCopyExternalRepresentation(
        key: *const AnyObject,
        error: *mut *mut AnyObject,
    ) -> *mut NSData;
}

unsafe extern "C" {
    fn sysctl(
        name: *mut c_int,
        names: u32,
        old: *mut c_void,
        old_size: *mut usize,
        new: *mut c_void,
        new_size: usize,
    ) -> c_int;
    static mach_task_self_: u32;
    fn task_info(task: u32, flavor: u32, info: *mut u32, count: *mut u32) -> c_int;
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_size: *mut usize,
        new: *mut c_void,
        new_size: usize,
    ) -> c_int;
}

/// The model identifier, such as `iPad16,6`; `UIDevice` says only "iPad", and on
/// a Mac the iPad app is told the one of an iPad.
pub(super) fn model() -> String {
    if let Ok(simulated) = std::env::var("SIMULATOR_MODEL_IDENTIFIER") {
        return simulated;
    }
    named(if crate::reconnect::on_mac() {
        c"hw.model"
    } else {
        c"hw.machine"
    })
}

/// The shorter side of the iPad's screen in points.
pub(super) fn screen_side() -> Option<f32> {
    // SAFETY: a class method and a plain getter of UIScreen, called on the main
    // thread, where a session starts.
    let bounds: NSRect = unsafe {
        let screen: Option<Retained<AnyObject>> = msg_send![class!(UIScreen), mainScreen];
        msg_send![&*screen?, bounds]
    };
    let side = bounds.size.width.min(bounds.size.height) as f32;
    (side > 0.).then_some(side)
}

/// A text of the system by its name; empty without one.
fn named(name_of: &CStr) -> String {
    let mut name = [0_u8; 64];
    let mut size = name.len();
    // SAFETY: the name is a C string, and `size` bounds what is written into
    // `name`, which outlives the call; nothing is set.
    let status = unsafe {
        sysctlbyname(
            name_of.as_ptr(),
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

/// The version of iPadOS, or of macOS, where UIKit would name an iPadOS. Called
/// on the main thread, as UIKit wants.
pub(super) fn os() -> String {
    if crate::reconnect::on_mac() {
        return named(c"kern.osproductversion");
    }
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

/// What the system shows as the version, and the number of the bundle.
pub(super) fn bundle_version() -> Option<(String, String)> {
    let bundle = NSBundle::mainBundle();
    let text = |key: &str| {
        let value = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
        Some(value.downcast::<NSString>().ok()?.to_string())
    };
    text("CFBundleShortVersionString").zip(text("CFBundleVersion"))
}

/// When iPadOS started this process.
pub(super) fn process_started() -> Option<SystemTime> {
    const CTL_KERN: c_int = 1;
    const KERN_PROC: c_int = 14;
    const KERN_PROC_PID: c_int = 1;
    let pid = c_int::try_from(std::process::id()).ok()?;
    let mut name = [CTL_KERN, KERN_PROC, KERN_PROC_PID, pid];
    // `kinfo_proc` is 648 bytes long and begins with the `timeval` of the start.
    let mut info = [0_u64; 128];
    let mut size = size_of_val(&info);
    // SAFETY: `name` has four numbers, `size` bounds what is written into `info`,
    // which outlives the call; nothing is set.
    let status = unsafe {
        sysctl(
            name.as_mut_ptr(),
            4,
            info.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size < 16 || info[0] == 0 {
        return None;
    }
    // `tv_usec` is 32 bits long, with padding behind it.
    let micros = info[1] & u64::from(u32::MAX);
    Some(UNIX_EPOCH + Duration::from_secs(info[0]) + Duration::from_micros(micros))
}

/// `phys_footprint` of TASK_VM_INFO, in bytes.
pub(super) fn footprint() -> Option<u64> {
    const TASK_VM_INFO: u32 = 22;
    /// Where the field is in `task_vm_info`, in words of 8 bytes.
    const PHYS_FOOTPRINT: usize = 18;
    let mut info = [0_u64; 64];
    let mut count = u32::try_from(size_of_val(&info) / 4).ok()?;
    // SAFETY: the task is this one, `count` bounds what is written into `info` in
    // words of 4 bytes, and both outlive the call.
    let status = unsafe {
        task_info(
            mach_task_self_,
            TASK_VM_INFO,
            info.as_mut_ptr().cast(),
            &raw mut count,
        )
    };
    let filled = usize::try_from(count).ok()? / 2;
    (status == 0 && filled > PHYS_FOOTPRINT).then(|| info[PHYS_FOOTPRINT])
}

/// The private key with this tag, as the SDK stores it. `None` when there is
/// none. May wait for the Keychain: never on the UI thread.
pub(super) fn key_item(tag: &str) -> Result<Option<KeyItem>> {
    const NOT_FOUND: i32 = -25300;
    let refuse = |why: String| Err(Error::DeviceCheck(why));
    let query = NSMutableDictionary::<NSString, AnyObject>::new();
    let yes = NSNumber::numberWithBool(true);
    let tag = NSData::with_bytes(tag.as_bytes());
    let mut found: *mut AnyObject = std::ptr::null_mut();
    // SAFETY: the constants are CFStrings of Security.framework, which are
    // NSStrings; the query is a dictionary of property-list values and lives
    // through the call, which gives `found` at +1 or leaves it null.
    let status = unsafe {
        query.insert(kSecClass, kSecClassKey.as_ref());
        query.insert(kSecAttrKeyClass, kSecAttrKeyClassPrivate.as_ref());
        query.insert(kSecAttrApplicationTag, tag.as_ref());
        query.insert(kSecReturnAttributes, yes.as_ref());
        query.insert(kSecReturnRef, yes.as_ref());
        SecItemCopyMatching(Retained::as_ptr(&query).cast(), &raw mut found)
    };
    if status == NOT_FOUND {
        return Ok(None);
    }
    // SAFETY: see above; a null pointer becomes `None`.
    let found = unsafe { Retained::from_raw(found) };
    let Some(found) = found.filter(|_| status == 0) else {
        return refuse(format!("the Keychain answered {status}"));
    };
    let Ok(found) = found.downcast::<NSDictionary>() else {
        return refuse("the Keychain gave no attributes".into());
    };
    // SAFETY: plain lookups in the dictionary just received; the key reference is
    // a SecKey of this process, and the copies come at +1.
    unsafe {
        let value = |name: &NSString| -> Option<Retained<AnyObject>> {
            msg_send![&*found, objectForKey: name]
        };
        let text = |name: &NSString| {
            let text = value(name)?.downcast::<NSString>().ok()?;
            Some(text.to_string())
        };
        let Some(private) = value(kSecValueRef) else {
            return refuse("the Keychain gave no key".into());
        };
        let bytes = |key: &AnyObject| {
            let data = SecKeyCopyExternalRepresentation(key, std::ptr::null_mut());
            Retained::from_raw(data).map(|data| data.to_vec())
        };
        let public = Retained::from_raw(SecKeyCopyPublicKey(Retained::as_ptr(&private)));
        let Some(public) = public.and_then(|public| bytes(&public)) else {
            return refuse("the key has no public half".into());
        };
        let token = text(kSecAttrTokenID);
        let group = text(kSecAttrAccessGroup).unwrap_or_default();
        Ok(Some(KeyItem {
            enclave: token == Some(kSecAttrTokenIDSecureEnclave.to_string()),
            exportable: bytes(&private).is_some(),
            public,
            // The team's letters stay here.
            group: group
                .split_once('.')
                .map_or_else(String::new, |(_, group)| group.to_owned()),
        }))
    }
}

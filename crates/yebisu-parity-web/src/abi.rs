//! The wasm exports: UTF-8 JSON in linear memory, one screen per module.
#![allow(
    unsafe_code,
    reason = "a C ABI passes pointers; the page owns every buffer it asks for"
)]
use crate::Play;
use std::cell::RefCell;

/// The longest event the page may send, in bytes.
const MAX_EVENT: usize = 1 << 20;

thread_local! {
    static PLAY: RefCell<Option<Play>> = const { RefCell::new(None) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn millis(now: f64) -> u64 {
    if now.is_finite() && now > 0. {
        now as u64
    } else {
        0
    }
}

/// Gives the page a buffer of `len` bytes for an event.
#[unsafe(no_mangle)]
pub extern "C" fn play_alloc(len: usize) -> *mut u8 {
    let bytes = vec![0_u8; len.clamp(1, MAX_EVENT)].into_boxed_slice();
    Box::into_raw(bytes).cast()
}

/// Takes back a buffer from [`play_alloc`].
///
/// # Safety
/// `ptr` came from [`play_alloc`] with this `len`, and is freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn play_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let bytes = std::ptr::slice_from_raw_parts_mut(ptr, len.clamp(1, MAX_EVENT));
        // SAFETY: the caller passes a buffer of `play_alloc` with its length.
        drop(unsafe { Box::from_raw(bytes) });
    }
}

/// Starts a fresh screen.
#[unsafe(no_mangle)]
pub extern "C" fn play_start(now: f64) {
    PLAY.with_borrow_mut(|play| *play = Some(Play::new(millis(now))));
}

/// Takes one JSON event.
///
/// # Safety
/// `ptr` came from [`play_alloc`] with this `len` and holds the event.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn play_event(ptr: *const u8, len: usize, now: f64) {
    if ptr.is_null() || len > MAX_EVENT {
        return;
    }
    // SAFETY: the caller passes a filled buffer of `play_alloc` with its length.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    if let Ok(event) = serde_json::from_slice(bytes) {
        PLAY.with_borrow_mut(|play| {
            if let Some(play) = play {
                play.event(&event, millis(now));
            }
        });
    }
}

/// Lets time pass; 1 when the view changed.
#[unsafe(no_mangle)]
pub extern "C" fn play_tick(now: f64) -> u32 {
    PLAY.with_borrow_mut(|play| {
        play.as_mut()
            .map_or(0, |play| u32::from(play.tick(millis(now))))
    })
}

/// The view: a little-endian length and then the JSON.
#[unsafe(no_mangle)]
pub extern "C" fn play_view() -> *const u8 {
    let json = PLAY.with_borrow(|play| {
        play.as_ref()
            .map_or_else(|| "null".to_owned(), |play| play.view().to_string())
    });
    OUT.with_borrow_mut(|out| {
        out.clear();
        out.extend_from_slice(&u32::try_from(json.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(json.as_bytes());
        out.as_ptr()
    })
}

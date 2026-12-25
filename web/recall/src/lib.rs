//! What the try-it page calls. Requests and answers are JSON in the module's
//! memory; a drawn screen is a row of numbers, because it changes many times a
//! second. The page is the only caller and there is one thread.

pub mod bundle;
mod cells;
mod engine;
mod text;

pub use engine::Engine;

use std::{cell::RefCell, sync::Arc};

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

/// Room for `len` bytes, which the page fills. `release` gives it back.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0_u8; len].into_boxed_slice()).cast()
}

/// Takes back what `alloc` or `call` handed out.
///
/// # Safety
/// `at` and `len` are exactly what was handed out, and only once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn release(at: *mut u8, len: usize) {
    drop(unsafe { take(at, len) });
}

/// # Safety
/// As for [`release`].
unsafe fn take(at: *mut u8, len: usize) -> Box<[u8]> {
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(at, len)) }
}

/// Opens a night that the page wrote into memory from `alloc`, and keeps it.
/// Returns 1 when it reads.
///
/// # Safety
/// As for [`release`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load(at: *mut u8, len: usize) -> u32 {
    let bytes: Arc<[u8]> = unsafe { take(at, len) }.into();
    let engine = Engine::open(bytes).ok();
    let read = engine.is_some();
    ENGINE.with_borrow_mut(|slot| *slot = engine);
    u32::from(read)
}

/// Answers a request; takes the request's memory back. The answer's address is
/// in the high half and its length in the low one, and the page releases it.
///
/// # Safety
/// As for [`release`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn call(at: *mut u8, len: usize) -> u64 {
    let request = unsafe { take(at, len) };
    let answer = ENGINE.with_borrow_mut(|slot| {
        slot.as_mut().map_or_else(
            || br#"{"error":"no recording"}"#.to_vec(),
            |engine| engine.call(&request),
        )
    });
    let answer = answer.into_boxed_slice();
    let len = answer.len() as u64;
    ((Box::into_raw(answer).cast::<u8>() as u64) << 32) | len
}

/// The screen as numbers, valid until the next call; see `cells`.
#[unsafe(no_mangle)]
pub extern "C" fn screen() -> *const u32 {
    ENGINE.with_borrow_mut(|slot| {
        slot.as_mut()
            .map_or(std::ptr::null(), |engine| engine.cells().as_ptr())
    })
}

//! Three plain WebAssembly functions instead of a binding generator, so the
//! page needs no build tool. The page is single-threaded and copies its request
//! into the buffer that `bell_input` returns.

// The only reason is the attribute that keeps a function's name in the module.
#![allow(unsafe_code)]

use crate::stage::Stage;
use std::cell::RefCell;

thread_local! {
    static STAGE: RefCell<Stage> = RefCell::new(Stage::default());
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Makes room for a request of `length` bytes and says where it goes.
#[unsafe(no_mangle)]
pub extern "C" fn bell_input(length: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|input| {
        input.clear();
        input.resize(length, 0);
        input.as_mut_ptr()
    })
}

/// Answers the request; returns the length of the reply.
#[unsafe(no_mangle)]
pub extern "C" fn bell_call() -> usize {
    let reply = INPUT.with_borrow(|input| STAGE.with_borrow_mut(|stage| stage.call(input)));
    OUTPUT.with_borrow_mut(|output| {
        *output = reply.into_bytes();
        output.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bell_output() -> *const u8 {
    OUTPUT.with_borrow(|output| output.as_ptr())
}

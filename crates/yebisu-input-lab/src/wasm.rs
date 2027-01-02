//! The page's way in: a request is written byte by byte, `run` answers it,
//! and the answer is read byte by byte. No pointer crosses the border.
#![allow(
    unsafe_code,
    reason = "exported names; there is no unsafe operation here"
)]
use std::cell::RefCell;

use serde_json::{Value, json};

use crate::web::Session;

#[derive(Default)]
struct Desk {
    request: Vec<u8>,
    answer: Vec<u8>,
    session: Option<Session>,
}

thread_local! {
    static DESK: RefCell<Desk> = RefCell::default();
}

#[unsafe(no_mangle)]
pub extern "C" fn put(byte: u32) {
    DESK.with_borrow_mut(|desk| desk.request.push(byte as u8));
}

/// Answers the request written so far and returns the answer's length.
#[unsafe(no_mangle)]
pub extern "C" fn run() -> u32 {
    DESK.with_borrow_mut(|desk| {
        let request: Value =
            serde_json::from_slice(&std::mem::take(&mut desk.request)).unwrap_or(Value::Null);
        let session = desk.session.get_or_insert_with(|| Session::new(&json!({})));
        desk.answer = session.call(&request).to_string().into_bytes();
        desk.answer.len() as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn get(index: u32) -> u32 {
    DESK.with_borrow(|desk| {
        desk.answer
            .get(index as usize)
            .copied()
            .map_or(0, u32::from)
    })
}

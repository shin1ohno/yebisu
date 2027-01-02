use super::*;
use std::{error::Error, sync::mpsc, time::Duration};

type Outcome = Result<(), Box<dyn Error>>;

/// Not even what kind of file it is.
#[test]
fn nothing_of_a_file_is_read_before_its_turn() -> Outcome {
    let turn = UNPACKING.lock().unwrap_or_else(PoisonError::into_inner);
    let (tell, told) = mpsc::channel();
    let other = std::thread::spawn(move || tell.send(unpack(b"no picture").is_none()));
    let early = told.recv_timeout(Duration::from_millis(300));
    assert_eq!(early, Err(mpsc::RecvTimeoutError::Timeout));
    drop(turn);
    assert!(told.recv_timeout(Duration::from_secs(60))?);
    other.join().map_err(|_| "the thread failed")??;
    Ok(())
}

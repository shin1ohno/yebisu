use super::*;
use std::io::{Read, Write};

const SOON: Duration = Duration::from_secs(5);

fn ok<T>(result: io::Result<T>) -> T {
    result.unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn the_last_words_of_a_closed_connection_are_read() {
    let (mut here, mut there) = ok(UnixStream::pair());
    ok(there.write_all(b"the answer\n"));
    drop(there);
    ok(read(&here, SOON));
    ok(write(&here, SOON));
    let mut heard = String::new();
    ok(here.read_to_string(&mut heard));
    assert_eq!(heard, "the answer\n");
    assert!(here.write_all(b"too late").is_err());
}

#[test]
fn an_open_connection_waits_as_long_as_it_is_told() {
    let (mut here, _there) = ok(UnixStream::pair());
    ok(read(&here, Duration::from_millis(20)));
    assert!(here.read(&mut [0; 1]).is_err());
    assert!(read(&here, Duration::ZERO).is_err());
}

//! The in-memory pair keeps the socket's promises. Run it here with `cargo
//! test`; the browser build does not.
use lab_unixstream::UnixStream;
use std::{
    io::{self, Read, Write},
    time::Duration,
};

#[test]
fn carries_bytes_times_out_and_ends() -> io::Result<()> {
    let (mut near, mut far) = UnixStream::pair()?;
    let reader = std::thread::spawn(move || -> io::Result<usize> {
        let mut all = vec![];
        far.read_to_end(&mut all)?;
        Ok(all.len())
    });
    near.write_all(&vec![7; 600_000])?;
    near.set_read_timeout(Some(Duration::from_millis(5)))?;
    let error = near.read(&mut [0; 4]).err().map(|error| error.kind());
    assert_eq!(error, Some(io::ErrorKind::WouldBlock));
    drop(near);
    let read = reader.join().map_err(|_| io::ErrorKind::Other)??;
    assert_eq!(read, 600_000);
    Ok(())
}

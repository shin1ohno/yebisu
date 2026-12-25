//! A ring ends one wait, and only one, with a socket and without.
use super::Wake;
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

const PAUSE: Duration = Duration::from_millis(100);

/// How long `wake` waits, and whether it found something on the socket.
fn waited(wake: &Wake, socket: Option<&TcpStream>) -> io::Result<(Duration, bool)> {
    let start = Instant::now();
    let readable = wake.wait(socket, Some(start + PAUSE))?;
    Ok((start.elapsed(), readable))
}

fn pair() -> io::Result<(TcpStream, TcpStream)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let near = TcpStream::connect(listener.local_addr()?)?;
    Ok((near, listener.accept()?.0))
}

/// While the link is down there is no socket, and a key rings: a ring that
/// stayed in the pipe would turn every later wait into a spin.
#[test]
fn a_ring_ends_one_wait_only() -> io::Result<()> {
    let (near, _far) = pair()?;
    for socket in [None, Some(&near)] {
        let wake = Wake::new()?;
        for _ in 0..3 {
            wake.ring();
            wake.ring();
            let (first, readable) = waited(&wake, socket)?;
            assert!(first < PAUSE, "the ring did not end the wait: {first:?}");
            assert!(!readable);
            let (second, readable) = waited(&wake, socket)?;
            assert!(second >= PAUSE, "the ring was heard twice: {second:?}");
            assert!(!readable);
        }
    }
    Ok(())
}

#[test]
fn bytes_on_the_socket_are_told_apart_from_a_ring() -> io::Result<()> {
    let (near, mut far) = pair()?;
    let wake = Wake::new()?;
    far.write_all(b"x")?;
    let (time, readable) = waited(&wake, Some(&near))?;
    assert!(readable && time < PAUSE, "{time:?}");
    wake.ring();
    assert!(waited(&wake, Some(&near))?.1, "both at once");
    assert!(
        !waited(&wake, None)?.1,
        "without the socket only a ring counts"
    );
    Ok(())
}

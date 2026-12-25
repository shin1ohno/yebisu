//! How a connection is made. The app dials over SSH, tests use a socket pair;
//! the link knows only these three halves.

use std::io::{Read, Write};

use crate::Fault;

/// Makes connections. Called on the link's own thread, so it may block.
pub trait Connect: Send + 'static {
    fn connect(&mut self) -> Result<Halves, Fault>;
}

impl<F> Connect for F
where
    F: FnMut() -> Result<Halves, Fault> + Send + 'static,
{
    fn connect(&mut self) -> Result<Halves, Fault> {
        self()
    }
}

/// One connection to the host program's standard input and output.
pub struct Halves {
    pub read: Box<dyn Read + Send>,
    pub write: Box<dyn Write + Send>,
    pub close: Box<dyn Close>,
}

/// Ends a connection.
pub trait Close: Send + 'static {
    /// Makes every blocked and later read and write of the other two halves
    /// return. Must not block.
    fn cut(&mut self);

    /// Takes the transport down and says why it ended, if it knows: the exit
    /// status of the remote command, for example. Called once, after
    /// [`cut`](Self::cut), on a thread of its own, so it may block.
    fn finish(self: Box<Self>) -> Option<Fault>;
}

#[cfg(unix)]
mod unix {
    use std::{io, net::Shutdown, os::unix::net::UnixStream};

    use super::{Close, Halves};
    use crate::Fault;

    impl Halves {
        /// For a transport that hands out one end of a socket pair. `finish`
        /// is [`Close::finish`].
        pub fn from_stream(
            stream: UnixStream,
            finish: impl FnOnce() -> Option<Fault> + Send + 'static,
        ) -> io::Result<Self> {
            Ok(Self {
                read: Box::new(stream.try_clone()?),
                write: Box::new(stream.try_clone()?),
                close: Box::new(Stream { stream, finish }),
            })
        }
    }

    struct Stream<F> {
        stream: UnixStream,
        finish: F,
    }

    impl<F: FnOnce() -> Option<Fault> + Send + 'static> Close for Stream<F> {
        fn cut(&mut self) {
            // Fails only when the other end is gone already.
            let _gone = self.stream.shutdown(Shutdown::Both);
        }

        fn finish(self: Box<Self>) -> Option<Fault> {
            (self.finish)()
        }
    }
}

//! Puts the photos of a message on a Herdr 1 host. Herdr 1 has no call that
//! stores a file and says where, so each photo goes over the host's own SSH
//! connection into a private folder for temporary files.
use std::{
    io::{ErrorKind, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use yebisu_parity::compose::SendFailure;

/// How long one photo can take.
const LIMIT: Duration = Duration::from_secs(60);
/// The most that a host can answer, with what its shell says on its own.
const ANSWER: usize = 8 * 1024;
const CHUNK: usize = 32 * 1024;

/// One photo for a host.
pub(crate) struct HostFile<'a> {
    pub host: &'a str,
    /// A name that yebisu made: letters, digits, `-` and `.`.
    pub name: &'a str,
    pub bytes: &'a [u8],
}

/// Stores a file and answers its path, or stops soon after the flag is set.
pub(crate) type Put =
    Arc<dyn Fn(HostFile<'_>, &AtomicBool) -> Result<String, SendFailure> + Send + Sync>;

/// Stores `size` bytes of its input and says `P <size> <path>`.
///
/// Every login shell passes the single-quoted text on as it is. `umask` and
/// `mktemp -d` keep other people of the host out.
fn command(name: &str, size: usize) -> String {
    format!(
        "/bin/sh -c 'umask 077; d=$(mktemp -d \"${{TMPDIR:-/tmp}}/yebisu-XXXXXX\") || exit 3; \
         f=\"$d/{name}\"; head -c {size} >\"$f\" || exit 4; \
         printf \"P %s %s\\n\" \"$(wc -c <\"$f\" | tr -d \" \")\" \"$f\"'"
    )
}

/// The way over SSH, as yebisu's other commands go.
#[cfg(target_os = "ios")]
pub(super) fn ssh() -> Put {
    Arc::new(|file, stop| {
        let command = crate::remote_sh::command(&command(file.name, file.bytes.len()));
        let (mut stream, tunnel) =
            sheprd_client::exec_ssh_stream(file.host, &command).map_err(|_| SendFailure::Upload)?;
        let result = stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .and_then(|()| stream.set_write_timeout(Some(Duration::from_millis(100))))
            .map_err(|_| SendFailure::Upload)
            .and_then(|()| exchange(&mut stream, file.bytes, stop));
        let _ = stream.shutdown(std::net::Shutdown::Both);
        crate::tunnel_end::end(&tunnel);
        result
    })
}

/// Sends the bytes and reads the answer. `stream` times out often, so that a
/// stop is seen.
fn exchange(
    stream: &mut (impl Read + Write),
    bytes: &[u8],
    stop: &AtomicBool,
) -> Result<String, SendFailure> {
    let end = Instant::now() + LIMIT;
    let waits = |error: std::io::Error| {
        if stop.load(Ordering::Acquire) {
            return Err(SendFailure::Cancelled);
        }
        match error.kind() {
            ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut
                if Instant::now() < end =>
            {
                Ok(())
            }
            ErrorKind::WouldBlock | ErrorKind::TimedOut => Err(SendFailure::TimedOut),
            _ => Err(SendFailure::Upload),
        }
    };
    let mut left = bytes;
    while !left.is_empty() {
        if stop.load(Ordering::Acquire) {
            return Err(SendFailure::Cancelled);
        }
        match stream.write(&left[..left.len().min(CHUNK)]) {
            Ok(0) => return Err(SendFailure::Upload),
            Ok(count) => left = &left[count..],
            Err(error) => waits(error)?,
        }
    }
    let mut answer = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        if let Some(path) = stored(&answer, bytes.len())? {
            return Ok(path);
        }
        if answer.len() > ANSWER {
            return Err(SendFailure::BadAnswer);
        }
        match stream.read(&mut buffer) {
            Ok(0) => return Err(SendFailure::Upload),
            Ok(count) => answer.extend_from_slice(&buffer[..count]),
            Err(error) => waits(error)?,
        }
    }
}

/// The path in a full answer line; other lines come from the host's shell.
fn stored(answer: &[u8], size: usize) -> Result<Option<String>, SendFailure> {
    let Some(end) = answer.iter().rposition(|byte| *byte == b'\n') else {
        return Ok(None);
    };
    for line in answer[..end].split(|byte| *byte == b'\n') {
        let Some(rest) = line.strip_prefix(b"P ") else {
            continue;
        };
        let Ok(rest) = std::str::from_utf8(rest) else {
            continue;
        };
        if let Some((count, path)) = rest.split_once(' ')
            && let Ok(count) = count.parse::<usize>()
        {
            // The disk of the host can be full.
            return if count == size {
                Ok(Some(path.to_owned()))
            } else {
                Err(SendFailure::Upload)
            };
        }
    }
    Ok(None)
}

#[cfg(all(test, unix))]
#[path = "host_files_tests.rs"]
mod tests;

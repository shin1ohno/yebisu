//! One script on the host over the in-process SSH client: the same key,
//! route and pinned host keys as every connection. `run_ssh_command` stops at
//! 64 KiB, less than most pictures, so this reads the stream itself.
use super::{
    Error,
    reader::{Bounds, Output, Run},
};
use crate::shell::hosts_sheet::{connect_error, stored_chain, tunnel_error};
use herdr_ssh::TunnelExit;
use std::{
    io::{ErrorKind, Read as _},
    net::Shutdown,
    sync::Arc,
    time::{Duration, Instant},
};

const SLICE: Duration = Duration::from_millis(50);
const CHUNK: usize = 32 * 1024;

pub(super) fn run() -> Run {
    Arc::new(|host, script, bounds, cancelled| {
        crate::core::remote::refuse_demo(host)
            .map_err(|error| Error::Ssh(super::text::line(&error.to_string(), 300)))?;
        let command = crate::remote_sh::command(script);
        let (mut stream, tunnel) = sheprd_client::exec_ssh_stream(host, &command)
            .map_err(|error| failed(&connect_error(error, &stored_chain(host), host)))?;
        let result = collect(host, &mut stream, &tunnel, bounds, cancelled);
        let _ = stream.shutdown(Shutdown::Both);
        crate::tunnel_end::end(&tunnel);
        result
    })
}

/// A connection failure as one safe line: it may quote the host.
fn failed(error: &crate::Error) -> Error {
    Error::Ssh(super::text::line(&error.to_string(), 300))
}

fn collect(
    host: &str,
    stream: &mut sheprd_client::Stream,
    tunnel: &herdr_ssh::Tunnel,
    bounds: Bounds,
    cancelled: &dyn Fn() -> bool,
) -> Result<Output, Error> {
    let deadline = Instant::now() + bounds.timeout;
    let guard = || {
        if cancelled() {
            Err(Error::Cancelled)
        } else if Instant::now() >= deadline {
            Err(Error::Timeout)
        } else {
            Ok(())
        }
    };
    stream
        .shutdown(Shutdown::Write)
        .and_then(|()| stream.set_read_timeout(Some(SLICE)))
        .map_err(|_| Error::Host)?;
    let mut bytes = Vec::new();
    let mut chunk = vec![0_u8; CHUNK];
    loop {
        guard()?;
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) if bytes.len() + count > bounds.output => return Err(Error::TooLarge),
            Ok(count) => bytes.extend_from_slice(&chunk[..count]),
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => return Err(Error::Host),
        }
    }
    let exit = loop {
        guard()?;
        if let Some(exit) = tunnel.wait_exit(SLICE) {
            break exit;
        }
    };
    let error = match exit {
        TunnelExit::Remote { exit_status, .. } => {
            let code = exit_status.and_then(|code| i32::try_from(code).ok());
            return Ok(Output { code, bytes });
        }
        TunnelExit::Ssh(failure) => herdr_ssh::Error::Failure(failure),
        TunnelExit::Jump { leg, failure } => herdr_ssh::Error::Jump { leg, failure },
    };
    Err(failed(&tunnel_error(error, &stored_chain(host), host)))
}

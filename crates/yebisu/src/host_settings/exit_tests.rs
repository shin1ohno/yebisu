use super::*;
use herdr_ssh::Failure;

fn remote(status: Option<u32>) -> TunnelExit {
    TunnelExit::Remote {
        exit_status: status,
        stderr_tail: b"SECRET-STDERR".to_vec(),
    }
}

#[test]
fn the_exit_table_is_fixed() {
    assert_eq!(classify(&remote(Some(0))), Exit::Present);
    assert_eq!(classify(&remote(Some(40))), Exit::Missing);
    for (status, error) in [
        (41, Error::UnsafePath),
        (42, Error::PermissionDenied),
        (43, Error::UnsupportedReader),
        (44, Error::ChangedDuringRead),
        (45, Error::TooLarge),
        (46, Error::UnknownReaderFailure),
        (126, Error::UnsupportedReader),
        (127, Error::UnsupportedReader),
    ] {
        assert_eq!(classify(&remote(Some(status))), Exit::Failed(error));
    }
}

#[test]
fn unlisted_statuses_signals_and_ssh_failures_are_never_missing_or_success() {
    for status in [1, 2, 39, 47, 125, 128, 255, 256, u32::MAX] {
        assert_eq!(
            classify(&remote(Some(status))),
            Exit::Failed(Error::ProtocolError)
        );
    }
    assert_eq!(classify(&remote(None)), Exit::Failed(Error::ProtocolError));
    assert_eq!(
        classify(&TunnelExit::Ssh(Failure::Auth)),
        Exit::Failed(Error::Transport)
    );
    assert_eq!(
        classify(&TunnelExit::Ssh(Failure::Cancelled)),
        Exit::Failed(Error::Cancelled)
    );
}

#[test]
fn the_stderr_tail_never_reaches_the_classification() {
    for status in [Some(0), Some(40), Some(46), Some(3), None] {
        assert!(!format!("{:?}", classify(&remote(status))).contains("SECRET"));
    }
}

//! What the unit tests share.

#![allow(clippy::unwrap_used)]

use std::{fs::Permissions, os::unix::fs::PermissionsExt as _};

/// A directory that may be a state directory: nobody else may enter it.
pub(crate) fn private_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        // The system's own folder is too long for a socket's address on macOS.
        .tempdir_in("/tmp")
        .unwrap()
}

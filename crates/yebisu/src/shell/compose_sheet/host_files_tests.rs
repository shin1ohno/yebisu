//! The upload's command in a real shell, and answers that are wrong.
use super::*;
use std::{
    os::unix::{fs::PermissionsExt, net::UnixStream},
    process::{Command, Stdio},
};

/// Runs `command` as an SSH server does: the user's shell gets it as text, and
/// its input stays open.
fn host(shell: &str, command: &str, folder: &std::path::Path) -> (UnixStream, std::process::Child) {
    let (here, there) = UnixStream::pair().unwrap_or_else(|error| panic!("{error}"));
    here.set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap_or_else(|error| panic!("{error}"));
    let input: std::os::fd::OwnedFd = there
        .try_clone()
        .unwrap_or_else(|error| panic!("{error}"))
        .into();
    let output: std::os::fd::OwnedFd = there.into();
    let child = Command::new(shell)
        .arg("-c")
        .arg(command)
        .env("TMPDIR", folder)
        .stdin(Stdio::from(input))
        .stdout(Stdio::from(output))
        .spawn()
        .unwrap_or_else(|error| panic!("{shell}: {error}"));
    (here, child)
}

fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("yebisu {name} {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    folder
}

#[test]
fn the_command_stores_the_exact_bytes_where_only_the_user_can_read_them() {
    let folder = folder("host files");
    let bytes: Vec<u8> = (0..300_000_u32).flat_map(u32::to_le_bytes).collect();
    for shell in ["/bin/sh", "/bin/bash"] {
        let text = command("photo-1.jpg", bytes.len());
        let (mut stream, mut child) = host(shell, &text, &folder);
        let path = exchange(&mut stream, &bytes, &AtomicBool::new(false))
            .unwrap_or_else(|error| panic!("{shell}: {error}"));
        assert!(path.ends_with("/photo-1.jpg"), "{path}");
        assert!(path.starts_with(folder.to_str().unwrap_or_default()));
        let stored = std::fs::read(&path).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(stored, bytes);
        for (file, mode) in [
            (std::path::Path::new(&path), 0o600),
            (
                std::path::Path::new(&path).parent().unwrap_or(&folder),
                0o700,
            ),
        ] {
            let found = std::fs::metadata(file).unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(found.permissions().mode() & 0o777, mode, "{file:?}");
        }
        // The command ended by itself, although its input is still open.
        assert!(child.wait().is_ok_and(|status| status.success()));
    }
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_host_that_cannot_store_the_photo_is_an_upload_failure() {
    let missing = std::path::Path::new("/nowhere/at all");
    let (mut stream, mut child) = host("/bin/sh", &command("photo-1.jpg", 3), missing);
    assert_eq!(
        exchange(&mut stream, b"abc", &AtomicBool::new(false)),
        Err(SendFailure::Upload)
    );
    assert!(child.wait().is_ok_and(|status| !status.success()));
}

/// A host that answers `text` to everything.
struct Answers(&'static [u8]);

impl Read for Answers {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for Answers {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn only_a_whole_line_with_the_right_size_is_an_answer() {
    let go = AtomicBool::new(false);
    let answer = |text| exchange(&mut Answers(text), b"abc", &go);
    assert_eq!(answer(b"P 3 /tmp/a b\n"), Ok("/tmp/a b".into()));
    // What a login shell prints on its own.
    assert_eq!(answer(b"Welcome!\nP me\nP 3 /tmp/a\n"), Ok("/tmp/a".into()));
    assert_eq!(answer(b"P 2 /tmp/a\n"), Err(SendFailure::Upload));
    assert_eq!(answer(b"P 3 /tmp/a"), Err(SendFailure::Upload));
    assert_eq!(answer(b""), Err(SendFailure::Upload));
}

#[test]
fn a_cancelled_upload_stops() {
    assert_eq!(
        exchange(&mut Answers(b""), b"abc", &AtomicBool::new(true)),
        Err(SendFailure::Cancelled)
    );
}

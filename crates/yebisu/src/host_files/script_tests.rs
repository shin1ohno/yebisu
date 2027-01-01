use super::{START, answer, read};
use crate::host_files::{Error, HostPath, MAX_FILE, test_support::Host};

fn reads(host: &Host, path: &HostPath) -> Result<Vec<u8>, Error> {
    let output = host.sh(&read(path));
    answer(output.code, output.bytes)
}

#[test]
fn a_file_arrives_byte_for_byte_whatever_its_name() {
    let host = Host::new("read");
    let bytes: Vec<u8> = (0..=255).cycle().take(200_000).collect();
    for name in [
        "plain.md",
        "-rf",
        "it's $(touch pwned) `touch pwned`; \"x\" \\n %s !.md",
        "new\nline.md",
        "日本.md",
    ] {
        host.write(name, &bytes);
        assert_eq!(
            reads(&host, &host.path(name)),
            Ok(bytes.clone()),
            "{name:?}"
        );
    }
    assert!(!host.0.join("pwned").exists(), "a name was evaluated");
}

#[test]
fn a_path_under_the_login_folder_is_found() {
    let host = Host::new("home");
    host.write("notes/~ a.md", "hello");
    let path = HostPath::resolve("~/notes/~ a.md", None).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(reads(&host, &path), Ok(b"hello".to_vec()));
}

#[test]
fn what_is_no_readable_file_says_so_and_never_hangs() {
    let host = Host::new("refuse");
    std::fs::create_dir(host.0.join("folder")).unwrap_or_else(|e| panic!("{e}"));
    let fifo = std::process::Command::new("mkfifo")
        .arg(host.0.join("pipe"))
        .status()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(fifo.success());
    let big = std::fs::File::create(host.0.join("big")).unwrap_or_else(|e| panic!("{e}"));
    big.set_len(MAX_FILE as u64 + 1)
        .unwrap_or_else(|e| panic!("{e}"));
    for (name, error) in [
        ("none.md", Error::Missing),
        ("folder", Error::Folder),
        ("pipe", Error::Special),
        ("big", Error::TooLarge),
    ] {
        let output = host.sh(&read(&host.path(name)));
        assert!(output.bytes.len() < 100, "{name}: sent anyway");
        assert_eq!(answer(output.code, output.bytes), Err(error), "{name}");
    }
}

#[test]
fn what_a_login_profile_prints_is_not_the_file() {
    let mut bytes = b"Welcome!\n".to_vec();
    bytes.extend_from_slice(START);
    bytes.extend_from_slice(b"text");
    assert_eq!(answer(Some(0), bytes), Ok(b"text".to_vec()));
    assert_eq!(answer(Some(0), b"no shell here".to_vec()), Err(Error::Host));
    assert_eq!(answer(Some(127), START.to_vec()), Err(Error::Host));
}

/// Some files of `/proc` never end; all of them say they are empty.
#[cfg(target_os = "linux")]
#[test]
fn a_file_without_an_end_is_not_read() {
    let host = Host::new("endless");
    for file in ["/proc/version", "/proc/self/status", "/proc/kmsg"] {
        let path = HostPath::resolve(file, None).unwrap_or_else(|e| panic!("{e:?}"));
        let read = reads(&host, &path);
        // Only root may open the kernel's log.
        let denied = file == "/proc/kmsg" && read == Err(Error::Denied);
        assert!(denied || read == Ok(Vec::new()), "{file}: {read:?}");
    }
}

//! The setup command, run by a real shell in a made-up home.
use super::*;
use std::{os::unix::fs::PermissionsExt, path::Path, process::Command};

const LINE: &str = "restrict ssh-ed25519 RkFLRQ== it's $HOME `id` herdr-ipad";

fn run(home: &Path, line: &str) {
    let status = Command::new("sh")
        .args(["-c", &command(line)])
        .env("HOME", home)
        .status()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(status.success());
}

fn mode(path: &Path) -> u32 {
    let data = std::fs::metadata(path).unwrap_or_else(|e| panic!("{e}"));
    data.permissions().mode() & 0o777
}

#[test]
fn the_setup_command_adds_the_key_and_keeps_every_other() {
    let home = std::env::temp_dir().join(format!("yebisu-setup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap_or_else(|e| panic!("{e}"));
    let keys = home.join(".ssh/authorized_keys");
    run(&home, LINE);
    assert_eq!((mode(&home.join(".ssh")), mode(&keys)), (0o700, 0o600));
    // A file that ends without a new line: its last key must stay whole.
    std::fs::write(&keys, "ssh-ed25519 AAAA other").unwrap_or_else(|e| panic!("{e}"));
    run(&home, LINE);
    let text = std::fs::read_to_string(&keys).unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_dir_all(&home);
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines, ["ssh-ed25519 AAAA other", LINE]);
}

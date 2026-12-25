//! Issue 136: the update advice names who owns the host's install.
use super::*;
use crate::shell::sidebar::model::{OfflineReason, offline_reason};
use std::{fs, os::unix::fs::PermissionsExt as _, os::unix::fs::symlink, process::Command};

fn text(mismatch: Mismatch, path: Option<&str>) -> String {
    let error = Error::Core(sheprd_core_client::Error::Compat(mismatch));
    let error = explain(error, || path.map(str::to_owned));
    assert_eq!(
        super::super::ended_code(false, &error),
        "herdr2_incompatible"
    );
    let text = error.to_string();
    assert_eq!(
        offline_reason(&text),
        OfflineReason::VersionMismatch,
        "{text}"
    );
    assert!(!text.contains("Sheprd"), "{text}");
    text
}

fn old(version: &str) -> Mismatch {
    Mismatch::TooOld {
        have: version.into(),
    }
}

#[test]
fn issue_136_an_old_core_is_updated_where_it_was_installed() {
    for (path, owner) in [
        ("/nix/store/abc-herdr-core-0.1.9/bin/hc", "Nix"),
        ("/opt/homebrew/Cellar/herdr-core/0.1.9/bin/hc", "Homebrew"),
        ("/home/u/.local/share/mise/installs/herdr/0.1.9/hc", "mise"),
    ] {
        let text = text(old("0.1.9"), Some(path));
        assert!(text.contains("0.1.9") && text.contains(owner), "{text}");
        assert!(!text.contains("hc update"), "{text}");
    }
    for path in [Some("/home/u/.local/bin/hc"), None] {
        let text = text(old("0.1.9"), path);
        assert!(text.contains("`hc update` on the host"), "{text}");
    }
    let newer = text(Mismatch::Newer(2), None);
    assert!(newer.contains("update yebisu"), "{newer}");
    assert!(!newer.contains("hc update"), "{newer}");
    // The version is the host's own text.
    let odd = text(old(&format!("\u{1b}[31m0.1\n{}", "x".repeat(4000))), None);
    assert!(!odd.chars().any(char::is_control) && odd.chars().count() < 400);
}

#[test]
fn issue_136_the_hosts_program_is_followed_to_its_real_place() -> crate::Result<()> {
    let made = std::env::temp_dir().join(format!("ym{:x}", std::process::id()));
    let _ = fs::remove_dir_all(&made);
    let store = made.join("nix/store/abc-herdr-core/bin");
    let home = made.join("home");
    fs::create_dir_all(&store)?;
    fs::create_dir_all(home.join(".local/bin"))?;
    fs::write(store.join("herdr-core"), "#!/bin/sh\n")?;
    fs::set_permissions(store.join("herdr-core"), fs::Permissions::from_mode(0o755))?;
    symlink("herdr-core", store.join("hc"))?;
    // A profile folder that is a link, and a relative link into it.
    symlink(
        made.join("nix/store/abc-herdr-core"),
        home.join(".nix-profile"),
    )?;
    symlink("../../.nix-profile/bin/hc", home.join(".local/bin/hc"))?;
    let output = Command::new("/bin/sh")
        .args([
            "-c",
            &format!("echo Welcome!\n{}", remote_core::path_script()),
        ])
        .env_clear()
        .env("HOME", &home)
        .env("SHELL", "")
        .env("PATH", "/usr/bin:/bin")
        .output()?;
    let real = fs::canonicalize(store.join("herdr-core"))?;
    fs::remove_dir_all(&made)?;
    let path = said(&output.stdout).unwrap_or_default();
    assert_eq!(path, real.to_string_lossy());
    assert_eq!(Owner::of(&path), Owner::Nix);
    assert_eq!(said(b"Welcome!\n"), None);
    Ok(())
}

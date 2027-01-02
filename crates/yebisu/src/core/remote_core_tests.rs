//! Issue 1628: the scripts, run by a real `/bin/sh` over a private home.
use super::{connect_script, installed_script};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU32, Ordering},
};

/// A home whose name needs quoting; removed at the end.
struct Host(PathBuf);

impl Host {
    fn new() -> crate::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let home = std::env::temp_dir().join(format!(
            "yebisu-core-{}-{} ' $(touch hook-ran)",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&home)?;
        Ok(Self(home))
    }

    fn mise(&self) -> PathBuf {
        self.0.join(".local/share/mise")
    }

    fn executable(&self, path: &Path, body: &str) -> crate::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, format!("#!/bin/sh\n{body}\n"))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    /// Herdr 2 `name` that says how it was run, installed by mise as `tool`.
    fn install(&self, data: &Path, tool: &str, name: &str) -> crate::Result<()> {
        let installs = data.join("installs").join(tool);
        self.executable(
            &installs.join("0.1.21").join(name),
            r#"printf 'mise %s' "$*""#,
        )?;
        symlink("0.1.21", installs.join("latest"))?;
        Ok(())
    }

    fn shim(&self, data: &Path) -> crate::Result<PathBuf> {
        let shims = data.join("shims");
        for name in ["hc", "herdr-core"] {
            self.executable(&shims.join(name), ": > \"$HOME/shim-ran\"")?;
        }
        Ok(shims)
    }

    fn run(&self, command: &str, env: &[(&str, &Path)]) -> crate::Result<Output> {
        // A developer's own Herdr in a system folder is out of reach.
        let command = command
            .replace("/opt/homebrew/bin/", "/nonexistent/")
            .replace("/usr/local/bin/", "/nonexistent/");
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", &command])
            .env_clear()
            .env("HOME", &self.0)
            // No login shell; `remote_env_tests.rs` has those. Where SHELL is
            // unset bash, a Mac's /bin/sh, fills in the account's own, whose
            // /etc/profile evaluates PATH and would run the name above.
            .env("SHELL", "")
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&self.0);
        for (name, value) in env {
            shell.env(name, value);
        }
        let output = shell.output()?;
        for trace in ["shim-ran", "hook-ran"] {
            assert!(!self.0.join(trace).exists(), "{trace}");
        }
        Ok(output)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn path_with(dir: &Path) -> PathBuf {
    let mut path = dir.as_os_str().to_owned();
    path.push(":/usr/bin:/bin");
    path.into()
}

fn finds(host: &Host, env: &[(&str, &Path)], says: &str) -> crate::Result<()> {
    let probe = host.run(&installed_script(), env)?;
    assert!(probe.status.success(), "{probe:?}");
    assert_eq!(probe.stdout, b"installed\0", "{probe:?}");
    let connect = host.run(&connect_script("default")?, env)?;
    assert!(connect.status.success(), "{connect:?}");
    assert_eq!(
        String::from_utf8_lossy(&connect.stdout),
        format!("{says} connect --session default")
    );
    Ok(())
}

#[test]
fn issue_1628_herdr_2_installed_with_mise_is_found_and_opened() -> crate::Result<()> {
    for (tool, name) in [
        ("herdr-core", "herdr-core"),
        ("herdr-core", "bin/hc"),
        ("github-herdrdev-herdr-core", "hc"),
        ("herdr", "bin/herdr-core"),
    ] {
        let host = Host::new()?;
        host.install(&host.mise(), tool, name)?;
        let shims = path_with(&host.shim(&host.mise())?);
        finds(&host, &[], "mise")?;
        finds(&host, &[("PATH", &shims)], "mise")?;
    }
    Ok(())
}

#[test]
fn issue_1628_a_moved_mise_folder_is_followed_only_when_absolute() -> crate::Result<()> {
    for (variable, under) in [("MISE_DATA_DIR", ""), ("XDG_DATA_HOME", "mise")] {
        let host = Host::new()?;
        let value = host.0.join("moved ' $(touch hook-ran)");
        let data = value.join(under);
        host.install(&data, "herdr-core", "hc")?;
        let shims = path_with(&host.shim(&data)?);
        finds(&host, &[(variable, &value), ("PATH", &shims)], "mise")?;
    }
    let host = Host::new()?;
    host.install(&host.0.join("relative"), "herdr-core", "hc")?;
    let relative = Path::new("relative");
    let probe = host.run(&installed_script(), &[("MISE_DATA_DIR", relative)])?;
    assert!(probe.stdout.is_empty(), "{probe:?}");
    Ok(())
}

#[test]
fn issue_1628_a_shim_on_path_is_the_last_choice() -> crate::Result<()> {
    let host = Host::new()?;
    // Off PATH, a shim is not an install.
    let shims = host.mise().join("shims");
    host.executable(&shims.join("hc"), r#"printf 'shim %s' "$*""#)?;
    let probe = host.run(&installed_script(), &[])?;
    assert!(
        probe.status.success() && probe.stdout.is_empty(),
        "{probe:?}"
    );
    let connect = host.run(&connect_script("default")?, &[])?;
    assert_eq!(connect.status.code(), Some(127), "{connect:?}");
    // The host's own PATH names it, as before, and nothing better is there.
    finds(&host, &[("PATH", &path_with(&shims))], "shim")?;

    host.install(&host.mise(), "herdr-core", "hc")?;
    let bin = host.0.join("own");
    host.executable(&bin.join("hc"), r#"printf 'own %s' "$*""#)?;
    finds(&host, &[("PATH", &path_with(&bin))], "own")
}

#[test]
fn a_session_name_the_client_refuses_never_reaches_a_command() {
    assert!(connect_script("a; rm -rf ~").is_err());
}

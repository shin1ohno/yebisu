//! The command runs here in a real shell, with a program in place of
//! `yebisu-modhost`.
use super::*;
use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Output},
};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Outcome<Self> {
        let name = format!("yebisu-attach-{name}-{}", std::process::id());
        let home = Self(std::env::temp_dir().join(name));
        fs::create_dir_all(&home.0)?;
        Ok(home)
    }

    fn program(&self, place: &str, mode: u32) -> Outcome {
        let path = self.0.join(place).join("yebisu-modhost");
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(&path, "#!/bin/sh\necho \"$0 $*\"\ncat\nexit 3\n")?;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        Ok(())
    }

    /// As sshd does: the login shell gets the whole command as one text.
    fn run(&self, path: &Path) -> Outcome<Output> {
        let output = Command::new("/bin/sh")
            .args(["-c", &attach()])
            .env_clear()
            .env("HOME", &self.0)
            .env("PATH", path)
            .output()?;
        Ok(output)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn finds_the_program_where_a_login_shell_would() -> Outcome {
    let home = Home::new("local bin")?;
    home.program(".local/bin", 0o755)?;
    let output = home.run(Path::new("/usr/bin:/bin"))?;
    let said = String::from_utf8(output.stdout)?;
    assert!(
        said.trim()
            .ends_with(".local/bin/yebisu-modhost attach --proto 2"),
        "{said}"
    );
    assert_eq!(output.status.code(), Some(3), "its own exit status");
    Ok(())
}

#[test]
fn a_program_on_the_path_comes_first() -> Outcome {
    let home = Home::new("path")?;
    home.program(".local/bin", 0o755)?;
    home.program("own", 0o755)?;
    let path = format!("{}:/usr/bin:/bin", home.0.join("own").display());
    let output = home.run(Path::new(&path))?;
    let said = String::from_utf8(output.stdout)?;
    assert!(said.contains("/own/yebisu-modhost attach"), "{said}");
    Ok(())
}

#[test]
fn without_a_program_it_ends_as_a_shell_does() -> Outcome {
    let home = Home::new("none")?;
    // One that cannot be run is none.
    home.program(".cargo/bin", 0o644)?;
    let output = home.run(Path::new("/usr/bin:/bin"))?;
    assert_eq!(output.status.code(), Some(NOT_FOUND as i32));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    Ok(())
}

#[test]
fn a_quote_stays_inside_its_word() {
    assert_eq!(quote("it's"), r"'it'\''s'");
}

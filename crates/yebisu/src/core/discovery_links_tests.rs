//! The one listing of a host's folders that yebisu asks for: its spaces are
//! the folders of herdr-core's state directory, and one may be a link.
use super::{discovery::script, poll::listed_spaces};
use std::os::unix::fs::symlink;

#[test]
fn issue_282_a_folder_behind_a_link_is_a_folder_and_a_broken_link_is_not() -> crate::Result<()> {
    let home = std::env::temp_dir().join(format!("yebisu-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let state = home.join(".local/state/herdr-core");
    std::fs::create_dir_all(state.join("plain"))?;
    std::fs::create_dir_all(home.join("disk/moved"))?;
    std::fs::write(home.join("disk/notes"), "")?;
    std::fs::write(state.join("file"), "")?;
    symlink(home.join("disk/moved"), state.join("moved"))?;
    symlink("moved", state.join("twice"))?;
    symlink(home.join("disk/notes"), state.join("notes"))?;
    symlink(home.join("disk/gone"), state.join("gone"))?;
    // A link to itself is broken too, and must not end the whole list.
    symlink("loop", state.join("loop"))?;
    // With python3 on the host, and without it.
    for python in [true, false] {
        let mut program = script(false);
        if !python {
            program = program.replace("command -v python3", "false");
        }
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &program])
            .env_clear()
            .env("HOME", &home)
            .env("SHELL", "")
            .env("PATH", "/usr/bin:/bin")
            .output()?;
        assert!(output.status.success(), "python3 {python}: {output:?}");
        let names: Vec<_> = listed_spaces(&output.stdout).into_iter().collect();
        assert_eq!(names, ["moved", "plain", "twice"], "python3 {python}");
    }
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

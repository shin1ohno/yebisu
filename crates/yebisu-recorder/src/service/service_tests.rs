use super::*;
use crate::store::support::ok;

fn places() -> Places {
    Places {
        root: "/home/a b/state/yebisu-recorder".into(),
        binary: "/home/a b/.local/bin/100% \"r\"$x".into(),
        unit: "/home/a b/unit".into(),
        variables: [("XDG_STATE_HOME", "/home/a b/<state>".to_owned())].into(),
    }
}

#[test]
fn a_unit_takes_any_path() {
    let text = systemd::text(&places());
    assert!(
        text.contains("\nExecStart=\"/home/a b/.local/bin/100%% \\\"r\\\"$$x\" run\n"),
        "{text}"
    );
    assert!(text.contains("\nEnvironment=\"XDG_STATE_HOME=/home/a b/<state>\"\n"));
    assert!(text.lines().all(|line| !line.starts_with(' ')), "{text}");
}

#[test]
fn an_agent_takes_any_path() {
    let text = launchd::text(&places());
    assert!(
        text.contains("<string>/home/a b/&lt;state&gt;</string>"),
        "{text}"
    );
    assert_eq!(
        text.matches("<dict>").count(),
        text.matches("</dict>").count()
    );
    assert_eq!(text.matches("<key>").count(), 11);
}

#[test]
fn a_running_program_is_replaced_by_a_new_one() {
    let folder = ok(tempfile::tempdir());
    let (from, to) = (folder.path().join("from"), folder.path().join("bin/to"));
    ok(fs::write(&from, "one"));
    ok(copy_binary(&from, &to));
    let old = ok(fs::File::open(&to));
    ok(fs::write(&from, "two"));
    ok(copy_binary(&from, &to));
    assert_eq!(ok(fs::read_to_string(&to)), "two");
    assert_eq!(ok(std::io::read_to_string(old)), "one");
    assert_eq!(ok(fs::metadata(&to)).permissions().mode() & 0o777, 0o755);
    // Installing the installed one leaves it alone.
    ok(copy_binary(&to, &to));
    assert_eq!(ok(fs::read_to_string(&to)), "two");
}

#[test]
fn everything_goes_with_the_keys_first() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("root");
    ok(Root::create(&path));
    ok(destroy(&path));
    assert!(!path.exists());
    let link = folder.path().join("link");
    ok(std::os::unix::fs::symlink(folder.path(), &link));
    assert!(destroy(&link).is_err());
}

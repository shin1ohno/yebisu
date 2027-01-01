use super::*;
use crate::store::support::{Bench, ok, some};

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
        text.contains("\nExecStart=\"/home/a b/.local/bin/100%% \\\"r\\\"$x\" run\n"),
        "{text}"
    );
    assert!(text.contains("\nEnvironment=\"XDG_STATE_HOME=/home/a b/<state>\"\n"));
    assert!(text.lines().all(|line| !line.starts_with(' ')), "{text}");
    // `memory::one_heap` leaves a program alone that has such a setting.
    assert!(!text.contains("MALLOC_"), "{text}");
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
    assert_eq!(text.matches("<key>").count(), 13);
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

#[test]
fn a_shell_takes_any_path_as_one_word() {
    for path in ["/usr/bin/x-1.0", "/home/a b/it's $HOME;x", "/家/*"] {
        let script = format!("printf %s {}", systemd::for_shell(path));
        let said = some(call("sh", &["-c", &script]));
        assert_eq!(said, (true, path.to_owned()));
    }
    assert_eq!(systemd::for_shell("/usr/bin/x-1.0"), "/usr/bin/x-1.0");
}

/// The system answers `bootout` at once and needs some time to do it.
struct Launchd {
    /// How often it still says that the old one is there, and how often it then
    /// refuses a new one.
    ending: u32,
    refusing: u32,
    asked: Vec<String>,
}

impl Launchd {
    fn answer(&mut self, arguments: &[&str]) -> Option<(bool, String)> {
        self.asked.push(arguments[0].to_owned());
        let is_gui = arguments[1].starts_with("gui/");
        Some(match arguments[0] {
            "print" if is_gui || self.ending == 0 => (false, "not found".to_owned()),
            "print" => {
                self.ending -= 1;
                (true, "state = running".to_owned())
            }
            "bootstrap" if is_gui => (false, "125: no such domain".to_owned()),
            "bootstrap" if self.ending > 0 => panic!("the old one is still there"),
            "bootstrap" if self.refusing > 0 => {
                self.refusing -= 1;
                (false, "5: Input/output error".to_owned())
            }
            _ => (true, String::new()),
        })
    }
}

#[test]
fn an_update_waits_for_the_end_of_the_old_recorder() {
    let mut launchd = Launchd {
        ending: 7,
        refusing: 3,
        asked: Vec::new(),
    };
    let mut call = |arguments: &[&str]| launchd.answer(arguments);
    ok(launchd::start_with("unit", &mut call, Duration::ZERO));
    let asked = launchd.asked.join(" ");
    assert!(asked.starts_with("bootout bootout print"), "{asked}");
    // In each round for the screen's session, and then for the other one.
    assert!(asked.ends_with(&" bootstrap".repeat(8)), "{asked}");

    // One that never ends is told.
    let mut launchd = Launchd {
        ending: u32::MAX,
        refusing: 0,
        asked: Vec::new(),
    };
    let mut call = |arguments: &[&str]| launchd.answer(arguments);
    assert!(launchd::stop_with(&mut call, Duration::ZERO).is_err());
}

/// A Mac that is only reached from afar may have no launchd for the account.
#[test]
fn a_mac_that_refuses_the_service_is_told_how_to_start_it_by_hand() {
    let mut refuses = |_: &[&str]| Some((false, String::new()));
    let why = match launchd::start_with("unit", &mut refuses, Duration::ZERO) {
        Ok(()) => panic!("it runs"),
        Err(why) => why,
    };
    assert_eq!(why, "launchctl bootstrap failed");
    let said = launchd::by_hand(&places(), &why);
    let command = r#"nohup '/home/a b/.local/bin/100% "r"$x' run >/dev/null 2>&1 &"#;
    assert!(said.contains(&why) && said.ends_with(command), "{said}");
}

/// The service manager says that it stopped it, or that it could not. What counts
/// is whether a recorder runs.
#[test]
fn a_recorder_that_goes_on_is_not_said_to_be_gone() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("root");
    let root = ok(Root::create(&path));
    let again = Duration::from_millis(300);
    ok(end_recorder(&path, Err("no systemd".to_owned()), again));
    ok(end_recorder(&folder.path().join("none"), Ok(()), again));
    // Nobody answers for this one.
    let lock = ok(root.lock_soon());
    let why = match end_recorder(&path, Err("timed out".to_owned()), again) {
        Ok(()) => panic!("it runs"),
        Err(error) => error.to_string(),
    };
    assert!(
        why.contains("still runs") && why.contains("(timed out)"),
        "{why}"
    );
    drop(lock);

    // This one ends when it is asked to.
    let bench = Bench::new();
    let store = bench.store();
    let end = control::Stop::default();
    let status = || Ok(Status::default());
    let listener = ok(control::Listener::start(
        store.clone(),
        end.clone(),
        std::sync::Arc::default(),
        status,
    ));
    let recorder = thread::spawn(move || {
        while !end.load(std::sync::atomic::Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(10));
        }
        listener.stop();
        drop(store);
    });
    ok(end_recorder(
        &bench.path(),
        Err("by hand".to_owned()),
        again,
    ));
    assert!(recorder.join().is_ok() && !root::is_locked(&bench.path()));
}

//! The service files and the order in which the service manager is asked. No
//! real service manager is run here.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    cell::RefCell,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};
use yebisu_bell::{
    Error, Result,
    service::{LABEL, Manager, Outcome, Plan, Run, UNIT, files},
};

/// Writes down what it is asked, and refuses what `refuses` matches.
#[derive(Default)]
struct Asked {
    lines: RefCell<Vec<String>>,
    refuses: RefCell<Vec<&'static str>>,
}

impl Run for Asked {
    fn run(&self, program: &'static str, arguments: &[OsString]) -> Result<()> {
        let words: Vec<_> = arguments
            .iter()
            .map(|word| word.to_str().unwrap())
            .collect();
        let line = format!("{program} {}", words.join(" "));
        let refused = self.refuses.borrow().iter().any(|part| line.contains(part));
        self.lines.borrow_mut().push(line);
        if refused {
            return Err(Error::Command {
                program,
                reason: "no".to_owned(),
            });
        }
        Ok(())
    }
}

impl Asked {
    fn take(&self) -> Vec<String> {
        self.lines.take()
    }
}

fn plan(program: &str) -> Plan {
    Plan {
        program: PathBuf::from(program),
        state: PathBuf::from("/home/o/.local/state/yebisu-bell"),
        variables: vec![(
            "XDG_CONFIG_HOME".to_owned(),
            "/home/o/50% \"$x\"".to_owned(),
        )],
    }
}

#[test]
fn the_systemd_unit_quotes_what_systemd_would_read() {
    let unit = files::systemd_unit(&plan("/opt/a $b/yebisu-bell")).unwrap();
    assert_eq!(
        unit,
        "[Unit]\n\
         Description=yebisu-bell: agents' questions on the owner's devices\n\
         \n\
         [Service]\n\
         ExecStart=\"/opt/a $$b/yebisu-bell\" serve\n\
         Environment=\"XDG_CONFIG_HOME=/home/o/50%% \\\"$x\\\"\"\n\
         Restart=on-failure\n\
         RestartSec=5\n\
         TimeoutStopSec=15\n\
         LimitNOFILE=4096\n\
         UMask=0077\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    );
}

#[test]
fn the_launch_agent_is_a_property_list_with_escaped_text() {
    let list = files::launch_agent(&plan("/Users/o/A&B <1>/yebisu-bell")).unwrap();
    for part in [
        "<key>Label</key>\n\t<string>com.shin1ohno.yebisu-bell</string>",
        "\t\t<key>NumberOfFiles</key>\n\t\t<integer>4096</integer>",
        "\t\t<string>/Users/o/A&amp;B &lt;1&gt;/yebisu-bell</string>\n\t\t<string>serve</string>",
        "\t\t<key>XDG_CONFIG_HOME</key>\n",
        "<key>RunAtLoad</key>\n\t<true/>",
        "\t\t<key>SuccessfulExit</key>\n\t\t<false/>",
        "/yebisu-bell/serve.log</string>",
    ] {
        assert!(list.contains(part), "{part}");
    }
    let count = |tag: &str| list.matches(tag).count();
    for tag in ["dict", "array", "key", "string", "integer", "plist"] {
        let open = count(&format!("<{tag}>")) + count(&format!("<{tag} "));
        assert_eq!(open, count(&format!("</{tag}>")), "{tag}");
    }
    let bare = Plan {
        variables: Vec::new(),
        ..plan("/p")
    };
    let list = files::launch_agent(&bare).unwrap();
    assert!(!list.contains("EnvironmentVariables"));
}

#[test]
fn a_path_that_would_break_out_of_its_line_is_refused() {
    let plan = plan("/tmp/a\nExecStartPre=/bin/evil");
    assert!(files::systemd_unit(&plan).is_err());
    assert!(files::launch_agent(&plan).is_err());
    let mut odd = Plan {
        program: "/p".into(),
        ..plan
    };
    odd.variables = vec![("X".to_owned(), "1\nExecStartPre=/bin/evil".to_owned())];
    assert!(!files::systemd_unit(&odd).unwrap().contains("evil"));
}

#[test]
fn installing_with_systemd_twice_changes_nothing_the_second_time() {
    let home = tempfile::tempdir().unwrap();
    let units = home.path().join(".config/systemd/user");
    let manager = Manager::Systemd {
        units: units.clone(),
    };
    let asked = Asked::default();
    let install = |plan: &Plan| manager.install(plan, &asked).unwrap();
    assert_eq!(install(&plan("/p")), Outcome::Installed);
    let begin = [
        "systemctl --user daemon-reload".to_owned(),
        format!("systemctl --user enable {UNIT}"),
    ];
    let restart = format!("systemctl --user restart {UNIT}");
    let whole = |last: &String| [&begin[..], std::slice::from_ref(last)].concat();
    assert_eq!(asked.take(), whole(&restart));
    let file = units.join(UNIT);
    let written = fs::read_to_string(&file).unwrap();
    assert_eq!(written, files::systemd_unit(&plan("/p")).unwrap());

    assert_eq!(install(&plan("/p")), Outcome::Unchanged);
    let start = format!("systemctl --user start {UNIT}");
    assert_eq!(asked.take(), whole(&start));
    // Another program: the running one is replaced.
    assert_eq!(install(&plan("/q")), Outcome::Installed);
    assert_eq!(asked.take().last(), Some(&restart));
    assert_eq!(fs::read_dir(&units).unwrap().count(), 1, "no litter");

    assert_eq!(manager.uninstall(&asked).unwrap(), Outcome::Removed);
    assert!(!file.exists());
    let stop = format!("systemctl --user disable --now {UNIT}");
    assert_eq!(asked.take(), [stop, begin[0].clone()]);
    assert_eq!(manager.uninstall(&asked).unwrap(), Outcome::Absent);
    assert!(asked.take().is_empty());
}

#[test]
fn a_refusal_of_the_service_manager_is_passed_on_and_can_be_repeated() {
    let home = tempfile::tempdir().unwrap();
    let manager = Manager::Systemd {
        units: home.path().to_owned(),
    };
    let asked = Asked::default();
    asked.refuses.borrow_mut().push("enable");
    let error = manager.install(&plan("/p"), &asked).unwrap_err();
    assert_eq!(error.to_string(), "systemctl: no");
    asked.refuses.take();
    asked.take();
    // The file is there, but the service may not be: everything is asked again.
    assert_eq!(
        manager.install(&plan("/p"), &asked).unwrap(),
        Outcome::Unchanged
    );
    assert_eq!(asked.take().len(), 3);
}

#[test]
fn a_launch_agent_is_replaced_by_unloading_it_first() {
    let home = tempfile::tempdir().unwrap();
    let manager = Manager::LaunchAgent {
        agents: home.path().join("LaunchAgents"),
        uid: 501,
    };
    let file = manager.file();
    assert!(file.ends_with(format!("LaunchAgents/{LABEL}.plist")));
    let asked = Asked::default();
    let print = format!("launchctl print gui/501/{LABEL}");
    let bootout = format!("launchctl bootout gui/501/{LABEL}");
    let bootstrap = format!("launchctl bootstrap gui/501 {}", file.display());

    asked.refuses.borrow_mut().push("print");
    assert_eq!(
        manager.install(&plan("/p"), &asked).unwrap(),
        Outcome::Installed
    );
    assert_eq!(asked.take(), [print.clone(), bootstrap.clone()]);
    asked.refuses.take();
    assert_eq!(
        manager.install(&plan("/p"), &asked).unwrap(),
        Outcome::Unchanged
    );
    assert_eq!(asked.take(), std::slice::from_ref(&print));
    assert_eq!(
        manager.install(&plan("/q"), &asked).unwrap(),
        Outcome::Installed
    );
    assert_eq!(asked.take(), [print.clone(), bootout.clone(), bootstrap]);
    assert_eq!(manager.uninstall(&asked).unwrap(), Outcome::Removed);
    assert_eq!(asked.take(), [print, bootout]);
    assert!(!file.exists());
}

#[test]
fn lingering_is_advised_only_where_it_is_missing() {
    let system = tempfile::tempdir().unwrap();
    fs::write(system.path().join("owner"), "").unwrap();
    let systemd = Manager::Systemd {
        units: PathBuf::new(),
    };
    assert_eq!(systemd.advice(Some("owner"), system.path()), None);
    let advice = systemd.advice(Some("other"), system.path()).unwrap();
    assert!(advice.contains("loginctl enable-linger"));
    assert!(systemd.advice(None, Path::new("/nowhere")).is_some());
    let agent = Manager::LaunchAgent {
        agents: PathBuf::new(),
        uid: 501,
    };
    assert_eq!(agent.advice(Some("other"), system.path()), None);
}

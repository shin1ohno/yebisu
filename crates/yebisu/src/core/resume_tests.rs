use super::super::status::StatusMailbox;
use super::*;

/// A listed terminal running `app` (a bare shell for "") as process `pid`.
fn listed(address: &str, app: &str, pid: i32, extra: Value) -> Value {
    let mut terminal = json!({"address": address, "state": "live", "argv": ["zsh"],
        "cwd": "/w/app", "pid": pid});
    if !app.is_empty() {
        terminal["status"] = json!({"app": app, "state": "working", "title": ""});
    }
    if let (Some(terminal), Some(extra)) = (terminal.as_object_mut(), extra.as_object()) {
        terminal.extend(extra.clone());
    }
    terminal
}

fn after(address: &str, pid: i32) -> Value {
    listed(address, "", pid, json!({"reason": "stopped_by_restart"}))
}

#[test]
fn issue_1568_an_agent_a_restart_ended_is_offered_again() {
    let before = StatusMailbox::default();
    before.note_list(json!([
        listed("t1", "claude", 100, json!({})),
        listed("t2", "", 101, json!({})),
        listed(
            "t3",
            "claude",
            102,
            json!({"foreground": {"pid": 9, "name": "claude",
            "cwd": "/w/my it"}})
        ),
        listed("t4", "goose", 103, json!({})),
        listed("t5", "codex", 104, json!({})),
        listed("t6", "claude", 105, json!({})),
        listed("t7", "claude", 106, json!({})),
    ]));
    assert_eq!(before.offer("t1"), None, "it runs");
    // The user ends t6's agent; the host then restarts, and the app too.
    before.note_list(json!([
        listed("t1", "claude", 100, json!({})),
        listed("t2", "", 101, json!({})),
        listed(
            "t3",
            "claude",
            102,
            json!({"foreground": {"pid": 9, "name": "claude",
            "cwd": "/w/my it"}})
        ),
        listed("t4", "goose", 103, json!({})),
        listed("t5", "codex", 104, json!({})),
        listed("t6", "", 105, json!({})),
        listed("t7", "claude", 106, json!({})),
    ]));
    let mut saved = Agents::default();
    assert!(before.agents_into(&mut saved));
    assert!(!before.agents_into(&mut saved), "nothing new to save");
    let saved = Agents::read(&json!({"agents": saved.json()}));
    let now = StatusMailbox::default();
    let list = json!([
        after("t1", 200),
        after("t2", 201),
        after("t3", 202),
        after("t4", 203),
        // The user started something there meanwhile.
        listed(
            "t5",
            "",
            204,
            json!({"reason": "stopped_by_restart",
            "foreground": {"pid": 9, "name": "vim", "argv": ["vim"]}})
        ),
        after("t6", 205),
        // Another process, but no restart of the host.
        listed("t7", "", 206, json!({"reason": "exited"})),
    ]);
    // The first list may come before the file was read.
    now.note_list(list.clone());
    assert_eq!(now.offer("t1"), None);
    now.remember(&saved);
    now.note_list(list.clone());
    let command = |address: &str| now.offer(address).map(|offer| offer.command);
    let offer = now.offer("t1").unwrap_or_else(|| panic!("no offer"));
    assert_eq!(
        (offer.app.as_str(), offer.folder.as_str()),
        ("claude", "/w/app")
    );
    assert_eq!(offer.command.as_deref(), Some("claude --continue"));
    assert_eq!(
        command("t3"),
        Some(Some("cd -- '/w/my it' && claude --continue".into()))
    );
    assert_eq!(command("t4"), Some(None), "no command is known: text only");
    for none in ["t2", "t5", "t6", "t7"] {
        assert_eq!(now.offer(none), None, "{none}");
    }
    // It stays until it is used, and does not come back after.
    now.note_list(list.clone());
    assert!(now.offer("t1").is_some());
    now.forget_offer("t1");
    now.note_list(list);
    assert_eq!(now.offer("t1"), None);
}

/// The host names the folder: one that a shell, whichever it is, could read
/// as more than a folder is shown and never typed.
#[test]
fn issue_1568_a_folder_no_shell_may_misread_is_never_typed() {
    let offer = |folder: &str| {
        let agent = Agent {
            app: "claude".into(),
            folder: folder.into(),
            pid: None,
        };
        agent.offer("/home/me")
    };
    for hostile in [
        // The quoting of sh ends early in fish, and in PowerShell.
        r"/w/x\'; touch owned #",
        "/w/x\u{2019}; touch owned; \u{2019}",
        "/w/it's",
        "/w/$(touch owned)",
        "/w/`touch owned`",
        "/w/a\nb",
        "/w/%PATH%",
        "/w/hidden\u{202e}txt",
        r"C:\",
    ] {
        let offer = offer(hostile);
        assert_eq!(offer.command, None, "{hostile}");
        assert!(!offer.folder.is_empty(), "{hostile} is still named");
    }
    for (plain, typed) in [
        ("/w/app-1.2_x", "/w/app-1.2_x"),
        ("/w/日本語 メモ", "'/w/日本語 メモ'"),
        (r"C:\src\app", r"'C:\src\app'"),
    ] {
        let wanted = format!("cd -- {typed} && claude --continue");
        assert_eq!(offer(plain).command, Some(wanted));
    }
}

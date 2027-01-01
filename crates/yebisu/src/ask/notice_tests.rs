//! Which reports of a terminal wait for the owner.
use super::*;
use serde_json::json;

fn terminal(address: &str, status: serde_json::Value, argv: &[&str]) -> Terminal {
    let mut value = json!({"address": address, "state": "live", "pid": 7,
        "foreground": {"pid": 8, "argv": argv}});
    if !status.is_null() {
        value["status"] = status;
    }
    serde_json::from_value(value).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn only_a_reported_blocked_is_a_notice() {
    let blocked = json!({"app": "claude", "state": "blocked", "kind": "auth",
        "msg": "Sign\u{202e} in", "title": "claude\n2"});
    let terminals = [
        terminal("t1", blocked.clone(), &["claude"]),
        terminal(
            "t2",
            json!({"app": "codex", "state": "working"}),
            &["codex"],
        ),
        terminal("t3", serde_json::Value::Null, &["sh"]),
        // It shows `t1` and copies its status.
        terminal("t4", blocked, &["hc", "attach", "t1"]),
    ];
    let found = from_terminals("default", &terminals);
    assert_eq!(found.len(), 1);
    let notice = &found[0];
    assert_eq!((notice.place.address(), notice.pid), (Some("t1"), Some(7)));
    assert_eq!(notice.kind, Kind::Auth);
    assert_eq!(notice.message, "Sign<U+202E> in");
    assert_eq!(notice.title, "claude 2");
}

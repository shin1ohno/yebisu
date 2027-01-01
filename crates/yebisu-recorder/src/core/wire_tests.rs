use super::*;

fn read(line: &str) -> Option<Notice> {
    notice(line.as_bytes()).unwrap_or_else(|e| panic!("{e}"))
}

fn change(line: &str) -> Change {
    match read(line) {
        Some(Notice::Changed { address, change }) => {
            assert_eq!(address, "t7");
            change
        }
        other => panic!("{other:?}"),
    }
}

/// As herdr-core 0.1.13 sent it.
const CREATED: &str = r#"{"jsonrpc":"2.0","method":"event","params":{"data":{"address":"t7","argv":["bash","--norc"],"cols":200,"created_ms":1798106247014,"cwd":"/tmp","die_with_parent":false,"exit_code":null,"finished_ms":null,"identity":"ghostty","keep":true,"labels":{"night":"1"},"name":null,"notify":true,"parent":"t1","pid":5583,"reason":null,"reported":false,"rm":false,"rows":120,"screen":"exact","signal":null,"state":"live","status":null,"status_ms":null,"template":null,"title":"","turn":0},"seq":49,"terminal":"t7","type":"created"}}"#;

#[test]
fn a_created_event_is_the_whole_terminal() {
    let Change::Created(terminal) = change(CREATED) else {
        panic!("not created")
    };
    assert!(terminal.is_live() && terminal.is_local() && terminal.has_program());
    let record = terminal.record("night", "core-id");
    assert_eq!(record.created, Moment(1_798_106_247_014));
    assert_eq!((record.cols, record.rows), (200, 120));
    assert_eq!(record.parent.as_deref(), Some("t1"));
    assert_eq!(record.labels["night"], "1");
    assert_eq!(
        (record.session.as_str(), record.core.as_str()),
        ("night", "core-id")
    );
}

#[test]
fn each_small_event_carries_its_one_fact() {
    let event = |kind: &str, data: &str| {
        change(&format!(
            r#"{{"method":"event","params":{{"seq":1,"type":"{kind}","terminal":"t7","data":{data}}}}}"#
        ))
    };
    assert_eq!(
        event("size", r#"{"cols":90,"rows":20}"#),
        Change::Size { cols: 90, rows: 20 }
    );
    assert_eq!(
        event("title", r#"{"title":"build"}"#),
        Change::Title("build".into())
    );
    assert_eq!(
        event("turn", r#"{"turn":3,"state":"idle"}"#),
        Change::Turn(3)
    );
    assert_eq!(event("removed", "{}"), Change::Removed);
    assert_eq!(event("foreground", "null"), Change::Foreground(None));
    assert_eq!(
        event("status", r#"{"status":null,"records":{}}"#),
        Change::Status(None)
    );
    let Change::Status(Some(status)) = event(
        "status",
        r#"{"status":{"state":"blocked","kind":"permission","msg":"Apply?"}}"#,
    ) else {
        panic!("no status")
    };
    assert_eq!(status.status().kind.as_deref(), Some("permission"));
    let end = r#"{"exit_code":null,"finished_ms":null,"reason":"signaled","signal":9}"#;
    let Change::Lost(end) = event("lost", end) else {
        panic!("not lost")
    };
    assert_eq!(
        (end.signal, end.reason.as_str(), end.finished_ms),
        (Some(9), "signaled", None)
    );
}

#[test]
fn what_a_recorder_has_no_use_for_is_ignored() {
    for line in [
        r#"{"method":"heartbeat","params":{"seq":4}}"#,
        r#"{"method":"event","params":{"type":"doc","data":{"key":"x"}}}"#,
        r#"{"method":"event","params":{"type":"title","terminal":"box/t1","data":{"title":"x"}}}"#,
        r#"{"method":"event","params":{"type":"invented","terminal":"t7","data":[1]}}"#,
        r#"{"method":"later"}"#,
    ] {
        assert!(read(line).is_none(), "{line}");
    }
    assert!(notice(b"not json").is_err());
}

#[test]
fn a_field_of_another_kind_does_not_hide_a_terminal() {
    let line = r#"{"method":"missed","params":{"seq":9,"terminals":[
        {"address":"t7","state":"live","cols":"wide","argv":null,"progress":1,"exit_code":"x","labels":[1]},
        {"address":"t8","state":"finished","exit_code":3,"reason":"exited","finished_ms":5}]}}"#;
    let Some(Notice::Missed(snapshot)) = read(line) else {
        panic!("not missed")
    };
    let [first, second] = &snapshot.terminals[..] else {
        panic!("{snapshot:?}")
    };
    assert_eq!(
        (first.address.as_str(), first.cols, first.exit_code),
        ("t7", 0, None)
    );
    assert!(first.is_live() && !second.is_live());
    assert_eq!(
        (second.exit_code, second.reason.as_deref()),
        (Some(3), Some("exited"))
    );
}

#[test]
fn a_reply_is_a_result_or_a_reason() {
    let read = |text: &'static str| {
        reply(text.as_bytes())
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("no reply"))
    };
    let good = read(r#"{"id":4,"result":{"channel":3,"terminal":{"address":"t7"}}}"#);
    let result = good.result.unwrap_or_else(|e| panic!("{e:?}"));
    let attached: Attached =
        parse(result.get().as_bytes(), "attach").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        (good.id, attached.channel, attached.size_control),
        (4, 3, false)
    );
    let bad = read(
        r#"{"error":{"code":-32000,"data":{"hint":"read what it left","kind":"finished"},"message":"t1 has finished"},"id":5}"#,
    );
    assert!(bad.result.is_err_and(|refusal| refusal.is("finished")));
    assert!(matches!(reply(b"{\"method\":\"x\"}"), Ok(None)));
    assert!(reply(b"{\"id\":1}").is_err());
}

#[test]
fn versions_compare_by_number() {
    assert!(Version::parse("0.1.13") < Version::parse("0.1.23"));
    assert_eq!(Version::parse("0.2.0-beta"), Some(Version(0, 2, 0)));
    assert_eq!(Version::parse("nightly"), None);
}

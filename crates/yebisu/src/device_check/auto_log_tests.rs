use super::*;
use crate::device_check::{
    auto::tests::{why, write},
    bench_tests::scratch,
};

const LOG: &str = r#"{"event":"active","time":10.0,"pid":1}
{"event":"a_code_of_an_older_build","time":11.0,"pid":1,"ms":4}
{"event":"startup","time":20.5,"pid":7,"ms":0}
{"event":"window_opened","time":20.6,"pid":7,"ms":80}
{"event":"grace_held","time":30.0,"pid":7,"ms":9000}
"#;

#[test]
fn the_log_holds_this_launch_and_static_codes_only() {
    let path = scratch("auto-log").join("log.jsonl");
    assert!(log(&path, 7).is_err(), "no log");
    write(&path, LOG);
    assert_eq!(
        log(&path, 7).unwrap_or_else(|error| panic!("{error}")),
        "5 lines, 3 of this launch"
    );
    assert!(why(log(&path, 8)).contains("startup"));
    for (line, says) in [
        (
            r#"{"event":"active","time":1.0,"pid":7,"ms":1,"host":"x"}"#,
            "fields",
        ),
        (
            r#"{"event":"typed text","time":1.0,"pid":1,"ms":1}"#,
            "code",
        ),
        (
            r#"{"event":"not_listed","time":1.0,"pid":7,"ms":1}"#,
            "code",
        ),
        (r#"{"event":"panic","time":1.0,"pid":7,"ms":1}"#, "panic"),
        (r#"{"message":"hello"}"#, "fields"),
    ] {
        write(&path, &format!("{LOG}{line}\n"));
        assert!(why(log(&path, 7)).contains(says), "{line}");
    }
    let _ = path.parent().map(std::fs::remove_dir_all);
}

#[test]
fn a_code_counts_from_the_gestures_beginning_and_this_process() {
    let path = scratch("auto-codes").join("log.jsonl");
    write(&path, LOG);
    let at = |seconds: f64| UNIX_EPOCH + Duration::from_secs_f64(seconds);
    let codes =
        |pid, since| codes_since(&path, pid, since).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(codes(7, at(25.)), ["grace_held"]);
    assert!(codes(7, at(31.)).is_empty());
    assert!(codes(9, at(0.)).is_empty(), "another process");
    let _ = path.parent().map(std::fs::remove_dir_all);
}

/// "No grace period began" asks for every code of that kind.
#[test]
fn a_code_may_be_named_by_its_beginning() {
    for (wanted, found, fits) in [
        ("grace_*", "grace_held", true),
        ("grace_*", "startup", false),
        ("grace_held", "grace_held", true),
        ("grace", "grace_held", false),
    ] {
        assert_eq!(is_code(wanted, found), fits, "{wanted} and {found}");
    }
}

#[test]
fn a_log_rotated_during_the_session_is_read_whole() {
    let path = scratch("auto-rotated").join("log.jsonl");
    write(&crate::diagnostics::rotated(&path), LOG);
    let since = UNIX_EPOCH + Duration::from_secs(25);
    let codes = |path: &Path| codes_since(path, 7, since).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(codes(&path), ["grace_held"], "just rotated away");
    write(
        &path,
        "{\"event\":\"grace_return\",\"time\":31.0,\"pid\":7,\"ms\":10500}\n",
    );
    assert_eq!(codes(&path), ["grace_held", "grace_return"]);
    assert!(log(&path, 7).is_ok(), "its start is in the older file");
    let _ = path.parent().map(std::fs::remove_dir_all);
}

const FIRST: &str = r#"{"event":"startup","time":20.5,"pid":7,"ms":0}"#;
const WINDOW: &str = r#"{"event":"window_opened","time":20.6,"pid":7,"ms":80}"#;

/// Each check on this launch's lines, with the process begun at 20.4 s.
fn on(name: &str, lines: &str, started: Option<f64>) -> Finding {
    let path = scratch("auto-log-launch").join("log.jsonl");
    write(&path, lines);
    let started = started.map(|at| UNIX_EPOCH + Duration::from_secs_f64(at));
    let found = look(name, &path, 7, started);
    let _ = path.parent().map(std::fs::remove_dir_all);
    found
}

#[test]
fn each_line_of_this_launch_has_its_check() {
    let lines = |parts: &[&str]| parts.join("\n") + "\n";
    let whole = lines(&[FIRST, WINDOW]);
    for name in ["log", "log_pid", "log_startup", "log_window", "log_times"] {
        let found = on(name, &whole, Some(20.4));
        assert!(found.is_good(), "{name}: {found:?}");
        // The file of another process only.
        let other = on(name, &whole.replace("\"pid\":7", "\"pid\":8"), Some(20.4));
        assert!(matches!(other, Finding::Bad(_)), "{name}: {other:?}");
    }
    // After a restart iPadOS counts its processes from the beginning again, and the
    // file is older than that.
    let other = r#"{"event":"startup","time":9.0,"pid":8,"ms":0}"#;
    let (old, older) = (FIRST.replace("20.5", "3.5"), WINDOW.replace("20.6", "3.6"));
    let reused = lines(&[&old, &older, other, FIRST, WINDOW]);
    for name in ["log_startup", "log_times"] {
        let found = on(name, &reused, Some(20.4));
        assert!(found.is_good(), "{name}: {found:?}");
    }
    let missing = lines(&[&old, &older, other, FIRST]);
    for name in ["log", "log_window"] {
        let found = on(name, &missing, Some(20.4));
        assert!(matches!(found, Finding::Bad(_)), "{name}: {found:?}");
    }
    let error = r#"{"event":"window_error","time":20.7,"pid":7,"ms":90}"#;
    let active = r#"{"event":"active","time":20.45,"pid":7,"ms":0}"#;
    for (name, text, started, says) in [
        (
            "log_startup",
            lines(&[FIRST, FIRST, WINDOW]),
            20.4,
            "2 times",
        ),
        (
            "log_startup",
            lines(&[active, FIRST, WINDOW]),
            20.4,
            "active is first",
        ),
        ("log_window", lines(&[FIRST]), 20.4, "no window_opened"),
        (
            "log_window",
            lines(&[FIRST, WINDOW, error]),
            20.4,
            "could not be opened",
        ),
        // Kept from an earlier process with the same number.
        ("log_times", whole.clone(), 25.0, "-4.50 s"),
        ("log_times", lines(&[FIRST]), 20.4, "no window_opened"),
        (
            "log_times",
            whole.replace("20.6", "99999999999.5"),
            20.4,
            "window_opened is",
        ),
    ] {
        let found = on(name, &text, Some(started));
        assert!(
            matches!(&found, Finding::Bad(why) if why.contains(says)),
            "{name}: {found:?}, not {says}"
        );
    }
    // Only iPadOS says when a process began.
    assert!(matches!(on("log_times", &whole, None), Finding::Open(_)));
}

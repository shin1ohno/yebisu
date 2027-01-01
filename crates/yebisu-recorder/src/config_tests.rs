use super::*;
use crate::store::support::{ok, record};

fn excludes(rule: &str, at: &str) -> bool {
    holds(rule, at)
}

#[test]
fn the_file_of_a_new_installation_says_what_the_program_does() {
    assert_eq!(ok(Config::parse(DEFAULT)), Config::default());
    assert_eq!(ok(Config::parse("")), Config::default());
    assert_eq!(Config::default().max_bytes(), 50_000_000_000);
}

#[test]
fn a_rule_that_does_not_read_is_an_error() {
    for text in [
        "text_days = 0",
        "max_gb = -1",
        "max_gb = nan",
        "replay_day = 3",
        "[exclude]\ndirectory = [\"/x\"]",
        "[exclude]\nnames = [\" \"]",
        "[exclude",
    ] {
        let error = match Config::parse(text) {
            Ok(config) => panic!("{text} gives {config:?}"),
            Err(error) => error.to_string(),
        };
        assert!(error.starts_with("config.toml: "), "{error}");
    }
}

#[test]
fn a_directory_covers_what_is_in_it() {
    assert!(excludes("/a/b", "/a/b"));
    assert!(excludes("/a/b/", "/a/b/c/d"));
    assert!(!excludes("/a/b", "/a/bc"));
    assert!(!excludes("/a/b", "/a"));
    assert!(!excludes("/a/b", ""));
    assert!(excludes("/a/*/private", "/a/x/private/deep"));
    assert!(!excludes("/a/*/private", "/a/x/public"));
    assert!(excludes("/", "/anything"));
    let home = root::home();
    assert!(excludes(
        "~/secret",
        &home.join("secret/x").to_string_lossy()
    ));
    assert!(!excludes(
        "~other/secret",
        &home.join("secret/x").to_string_lossy()
    ));
}

#[test]
fn a_directory_is_covered_however_it_is_written() {
    for path in [
        "/work/open/../hidden",
        "/work//hidden/",
        "/work/./hidden/x",
        "//work/hidden/x/..",
        "/../work/hidden",
    ] {
        assert!(excludes("/work/hidden", path), "{path}");
        assert!(excludes("/work/hidden/", path) && excludes("/work/*/../hidden", path));
        assert!(!excludes("/work/open", path), "{path}");
    }
    assert!(!excludes("/work/hidden", "/work/hidden/../open"));
    assert!(excludes("/", "/work/..") && !excludes("/work", ".."));
}

#[test]
fn stars_stand_for_anything() {
    for (rule, text, wanted) in [
        ("abc", "abc", true),
        ("abc", "abcd", false),
        ("a*", "a", true),
        ("a*c", "abbbc", true),
        ("a*c", "abbb", false),
        ("*b*", "abc", true),
        ("*b*", "ac", false),
        ("a*bc*bc", "abcbc", true),
        ("a*bc*bc", "abc", false),
        ("*", "", true),
        ("あ*", "あい", true),
    ] {
        assert_eq!(fits(rule, text), wanted, "{rule} on {text}");
    }
}

#[test]
fn each_kind_of_rule_excludes_its_own() {
    let mut terminal = record("t1");
    terminal.name = Some("secret-plans".to_owned());
    terminal.labels = [("client".to_owned(), "acme".to_owned())].into();
    let excludes = |text: &str| {
        let config = ok(Config::parse(&format!("[exclude]\n{text}")));
        config.exclude.applies(&terminal, "/elsewhere")
    };
    assert!(!excludes(""));
    assert!(excludes("names = [\"secret-*\"]"));
    assert!(excludes("labels = [\"client\"]"));
    assert!(excludes("labels = [\"client=acme\"]"));
    assert!(!excludes("labels = [\"client=other\"]"));
    assert!(excludes("sessions = [\"default\"]"));
    assert!(excludes("directories = [\"/home/somebody\"]"));
    assert!(excludes("directories = [\"/elsewhere\"]"));
    assert!(!excludes("directories = [\"/nowhere\"]"));
}

#[test]
fn a_rule_counts_for_what_its_link_leads_to() {
    let folder = ok(tempfile::tempdir());
    let real = ok(folder.path().canonicalize());
    ok(std::fs::create_dir_all(real.join("disk/plans")));
    ok(std::os::unix::fs::symlink(
        real.join("disk"),
        real.join("link"),
    ));
    let excludes = |rule: &str, cwd: &str| {
        let rule = real.join(rule).display().to_string();
        let mut config = ok(Config::parse(&format!(
            "[exclude]\ndirectories = [{rule:?}]"
        )));
        config.exclude.follow_links();
        let mut terminal = record("t1");
        terminal.cwd = real.join(cwd).display().to_string();
        config.exclude.applies(&terminal, "")
    };
    assert!(excludes("link/plans", "disk/plans/a"));
    assert!(excludes("link/plans", "link/plans"));
    // One that is not there yet, and one for many.
    assert!(excludes("link/later", "disk/later/b"));
    assert!(excludes("link/p*", "disk/plans"));
    assert!(!excludes("link/plans", "disk/other"));
}

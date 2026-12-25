use super::{
    parse::{Wrong, parse},
    print::{size, time},
    *,
};
use yebisu_recall::model::Moment;

fn words(text: &str) -> std::result::Result<Command, Wrong> {
    parse(text.split_whitespace().map(OsString::from))
}

#[test]
fn every_command_is_understood() {
    for (text, wanted) in [
        ("run", Command::Run),
        ("serve", Command::Serve),
        ("install", Command::Install { dry_run: false }),
        ("install --dry-run", Command::Install { dry_run: true }),
        (
            "uninstall --forget-everything",
            Command::Uninstall {
                forget_everything: true,
            },
        ),
        ("status --json", Command::Status { json: true }),
        ("verify", Command::Verify { json: false }),
        ("--help", Command::Help),
        (
            "forget t1",
            Command::Act {
                action: Action::Forget,
                terminal: "t1".to_owned(),
            },
        ),
        (
            "export t1 /tmp/x",
            Command::Export {
                terminal: "t1".to_owned(),
                to: "/tmp/x".into(),
            },
        ),
        (
            "report --json --to 9 --from 5",
            Command::Report {
                from: Moment(5),
                to: Moment(9),
                json: true,
            },
        ),
        (
            "search --limit 7 --json -- cargo --json test",
            Command::Search {
                words: "cargo --json test".to_owned(),
                limit: 7,
                json: true,
            },
        ),
        (
            "search two words",
            Command::Search {
                words: "two words".to_owned(),
                limit: 100,
                json: false,
            },
        ),
        (
            "screen t1 5 77",
            Command::Screen {
                terminal: "t1".to_owned(),
                at: Moment(5),
                seq: Some(77),
            },
        ),
        (
            "terminals --from 5 --json",
            Command::Terminals {
                from: Some(Moment(5)),
                to: None,
                json: true,
            },
        ),
        ("import --dry-run", Command::Import { dry_run: true }),
    ] {
        assert_eq!(words(text), Ok(wanted), "{text}");
    }
}

#[test]
fn a_mistake_is_not_taken_for_something_else() {
    assert_eq!(words(""), Err(Wrong::NoCommand));
    assert_eq!(words("record"), Err(Wrong::Unknown("record".to_owned())));
    assert_eq!(words("forget"), Err(Wrong::Missing("the terminal")));
    assert_eq!(words("forget --all"), Err(Wrong::Missing("the terminal")));
    assert_eq!(words("export t1"), Err(Wrong::Missing("the folder")));
    assert_eq!(words("pause t1 t2"), Err(Wrong::TooMany("t2".to_owned())));
    assert_eq!(words("report --from 5"), Err(Wrong::Missing("--to")));
    assert_eq!(words("report --from"), Err(Wrong::Missing("--from")));
    assert_eq!(
        words("search --json --"),
        Err(Wrong::Missing("what to look for"))
    );
    assert_eq!(words("status -- x"), Err(Wrong::TooMany("--".to_owned())));
    let time = "a time like 2026-12-25T07:30";
    assert_eq!(
        words("screen t1 noon"),
        Err(Wrong::Invalid(time, "noon".to_owned()))
    );
    assert_eq!(
        words("status --yaml"),
        Err(Wrong::TooMany("--yaml".to_owned()))
    );
}

#[test]
fn moments_are_dates() {
    for (ms, wanted) in [
        (1, "1970-01-01T00:00:00Z"),
        (951_782_399_000, "2000-02-28T23:59:59Z"),
        (951_782_400_000, "2000-02-29T00:00:00Z"),
        (1_798_110_278_566, "2026-12-24T11:04:38Z"),
        (4_102_444_800_000, "2100-01-01T00:00:00Z"),
        (4_107_542_400_000, "2100-03-01T00:00:00Z"),
    ] {
        assert_eq!(time(Moment(ms)), wanted);
    }
    assert_eq!(time(Moment(0)), "-");
}

#[test]
fn sizes_are_short() {
    assert_eq!(size(999), "1 kB");
    assert_eq!(size(12_345_678), "12.3 MB");
    assert_eq!(size(50_000_000_000), "50.0 GB");
}

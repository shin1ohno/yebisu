//! The bounded list of terminals opened last.
use serde_json::json;
use yebisu_parity::Error;
use yebisu_parity::jump::{RECENT, Recents};

type Test = Result<(), Error>;

fn addresses(recents: &Recents) -> Vec<&str> {
    recents.iter().map(|item| item.address.as_str()).collect()
}

#[test]
fn the_last_opened_comes_first_and_is_listed_once() -> Test {
    let mut recents = Recents::default();
    recents.note("mac", "default", "t1", 100)?;
    recents.note("mac", "default", "t2", 200)?;
    recents.note("mac", "default", "t1", 300)?;
    assert_eq!(addresses(&recents), ["t1", "t2"]);
    assert_eq!(recents.last_used("mac", "default", "t1"), 300);
    assert_eq!(recents.last_used("mac", "default", "t9"), 0);
    // The same address on another host or in another session is another one.
    assert_eq!(recents.last_used("vps", "default", "t1"), 0);
    assert_eq!(recents.last_used("mac", "work", "t1"), 0);
    Ok(())
}

#[test]
fn only_the_newest_are_kept() -> Test {
    let mut recents = Recents::default();
    for n in 0..500 {
        recents.note("mac", "default", &format!("t{n}"), n)?;
    }
    assert_eq!(recents.iter().count(), RECENT);
    assert_eq!(addresses(&recents)[0], "t499");
    assert_eq!(recents.last_used("mac", "default", "t0"), 0);
    Ok(())
}

#[test]
fn a_clock_set_back_does_not_change_the_order() -> Test {
    let mut recents = Recents::default();
    recents.note("mac", "default", "t1", 5_000)?;
    recents.note("mac", "default", "t2", 10)?;
    assert_eq!(addresses(&recents), ["t2", "t1"]);
    assert_eq!(recents.last_used("mac", "default", "t2"), 5_001);
    recents.note("mac", "default", "t3", u64::MAX)?;
    recents.note("mac", "default", "t4", u64::MAX)?;
    assert_eq!(addresses(&recents)[0], "t4");
    Ok(())
}

#[test]
fn a_deleted_host_or_closed_terminal_leaves_the_list() -> Test {
    let mut recents = Recents::default();
    recents.note("mac", "default", "t1", 1)?;
    recents.note("vps", "default", "t1", 2)?;
    recents.note("mac", "default", "t2", 3)?;
    recents.forget("mac", "default", "t2");
    assert_eq!(addresses(&recents), ["t1", "t1"]);
    recents.forget_host("mac");
    assert_eq!(
        recents
            .iter()
            .map(|item| item.host.as_str())
            .collect::<Vec<_>>(),
        ["vps"]
    );
    Ok(())
}

#[test]
fn empty_and_very_long_names_are_refused() {
    let mut recents = Recents::default();
    let long = "x".repeat(513);
    for (host, address) in [
        ("", "t1"),
        ("mac", ""),
        (long.as_str(), "t1"),
        ("mac", long.as_str()),
    ] {
        assert_eq!(
            recents.note(host, "default", address, 1),
            Err(Error::Invalid("terminal"))
        );
    }
    // Herdr 1 has no session name: an empty one is fine.
    assert_eq!(recents.note("mac", "", "p1", 1), Ok(()));
    assert_eq!(recents.iter().count(), 1);
}

#[test]
fn the_saved_form_comes_back_the_same() -> Test {
    let mut recents = Recents::default();
    recents.note("mac", "default", "t1", 100)?;
    recents.note("サーバー", "仕事", "t2", u64::MAX)?;
    assert_eq!(Recents::from_json(&recents.to_json())?, recents);
    assert_eq!(
        Recents::from_json(&Recents::default().to_json())?,
        Recents::default()
    );
    Ok(())
}

#[test]
fn a_damaged_file_gives_what_can_be_read_or_a_clear_error() -> Test {
    let good = |address: &str, at: u64| json!({"host": "mac", "session": "", "address": address, "at_ms": at});
    let file = json!({"version": 1, "terminals": [
        good("old", 5), 7, {"host": "mac"}, good("new", 9), good("old", 8), good("", 9),
        {"host": "mac", "session": "", "address": "neg", "at_ms": -1},
    ]});
    let recents = Recents::from_json(&file)?;
    assert_eq!(addresses(&recents), ["new", "old"]);
    assert_eq!(recents.last_used("mac", "", "old"), 5);

    let invalid = Err(Error::Invalid("recent terminals"));
    for bad in [
        json!(null),
        json!([]),
        json!({"version": "1"}),
        json!({"version": 1}),
    ] {
        assert_eq!(Recents::from_json(&bad), invalid, "{bad}");
    }
    assert_eq!(
        Recents::from_json(&json!({"version": 2, "terminals": []})),
        Err(Error::NewerVersion)
    );
    let many: Vec<_> = (0..10_000).map(|n| good(&format!("t{n}"), n)).collect();
    let recents = Recents::from_json(&json!({"version": 1, "terminals": many}))?;
    assert_eq!(recents.iter().count(), RECENT);
    Ok(())
}

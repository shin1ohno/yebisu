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
    assert_eq!((RECENT, recents.iter().count()), (64, 64));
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
    let used = |address| recents.last_used("mac", "default", address);
    assert!(used("t4") > used("t3"));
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
    let longest = "x".repeat(512);
    assert_eq!(recents.note(&longest, &longest, &longest, 2), Ok(()));
    assert_eq!(recents.iter().count(), 2);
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
    // Of two entries for one terminal the newest counts.
    assert_eq!(recents.last_used("mac", "", "old"), 8);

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
    // Only the start of a huge file is read: four times what is kept.
    assert_eq!(addresses(&recents)[0], "t255");
    Ok(())
}

#[test]
fn a_time_from_a_damaged_file_does_not_end_the_order_of_later_ones() -> Test {
    let entry = |address: &str| json!({"host": "mac", "session": "", "address": address, "at_ms": u64::MAX});
    let file = json!({"version": 1, "terminals": [entry("t2"), entry("t1")]});
    let mut recents = Recents::from_json(&file)?;
    recents.note("mac", "", "t3", 1_000)?;
    recents.note("mac", "", "t4", 2_000)?;
    assert_eq!(addresses(&recents), ["t4", "t3", "t2", "t1"]);
    // The search only sees the times, so they must tell the order too.
    let used: Vec<u64> = recents.iter().map(|item| item.at_ms).collect();
    assert!(used.is_sorted_by(|newer, older| newer > older), "{used:?}");
    assert_eq!(Recents::from_json(&recents.to_json())?, recents);
    Ok(())
}

#[test]
fn a_terminal_opened_at_time_zero_was_opened() -> Test {
    let mut recents = Recents::default();
    recents.note("demo", "", "t1", 0)?;
    assert!(recents.last_used("demo", "", "t1") > recents.last_used("demo", "", "t2"));
    Ok(())
}

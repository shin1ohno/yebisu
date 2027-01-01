use super::*;
use chrono::TimeZone as _;

const ONE: &str = "0123456789abcdef0123456789abcdef01234567";
const TWO: &str = "fedcba9876543210fedcba9876543210fedcba98";

#[test]
fn the_build_knows_what_it_was_made_from() {
    for package in ["herdr-uikit", "sheprd-core-client"] {
        assert!(
            revision(package).is_some_and(|sha| is_commit(&sha)),
            "{package}"
        );
    }
    assert!(fork_pin().is_good(), "{:?}", fork_pin());
    assert_eq!(revision("no-such-package"), None);
}

#[test]
fn another_fork_than_the_pinned_one_is_noticed() {
    let lock = format!(
        "[[package]]\nname = \"sheprd-core-client\"\nversion = \"1\"\nsource = \"git+https://h/x?rev={ONE}#{ONE}\"\n\n[[package]]\nname = \"other\"\nsource = \"git+https://h/y#{TWO}\"\n"
    );
    assert_eq!(locked(&lock, "sheprd-core-client").as_deref(), Some(ONE));
    let without = "[[package]]\nname = \"sheprd-core-client\"\nversion = \"1\"\n\n[[package]]\nname = \"other\"\nsource = \"git+https://h/y#2\"\n";
    assert_eq!(
        locked(without, "sheprd-core-client"),
        None,
        "not its neighbour's"
    );
    let pin = |sha: &str| {
        let line = format!(
            "\"sheprd-core-client\" = {{ \"git\" = \"https://h/x\", \"rev\" = \"{sha}\" }}\n"
        );
        pinned(&line, "sheprd-core-client")
    };
    assert_eq!(
        compare(Some(ONE.into()), pin(ONE)),
        Finding::Good(ONE.into())
    );
    let other = compare(Some(ONE.into()), pin(TWO));
    assert!(
        matches!(&other, Finding::Bad(why) if why.contains("pins fedc")),
        "{other:?}"
    );
    assert!(matches!(compare(None, pin(ONE)), Finding::Bad(_)));
    assert!(matches!(
        compare(Some(ONE.into()), pin("main")),
        Finding::Bad(_)
    ));
}

fn profile_text(app: &str, ends: &str) -> String {
    format!(
        "0\u{82}garbage<?xml version=\"1.0\"?><plist><dict>\n<key>ExpirationDate</key>\n<date>{ends}</date>\n<key>Entitlements</key><dict><key>application-identifier</key>\n<string>{app}</string></dict></dict></plist>\u{1}"
    )
}

#[test]
fn a_profile_covers_the_app_and_is_valid() {
    let now = chrono::Utc
        .with_ymd_and_hms(2027, 1, 2, 0, 0, 0)
        .single()
        .unwrap_or_else(|| panic!("no such day"));
    let later = "2027-06-01T00:00:00Z";
    let of = |app: &str, ends: &str| valid(&profile_text(app, ends), now);
    for app in [
        "ABCDE12345.com.shin1ohno.yebisu",
        "ABCDE12345.*",
        "ABCDE12345.com.shin1ohno.*",
    ] {
        let found = of(app, later);
        assert!(found.is_good(), "{app}: {found:?}");
        assert!(
            !found.text().contains("ABCDE12345"),
            "no team in the record"
        );
    }
    for (app, ends, says) in [
        ("ABCDE12345.com.example.other", later, "does not cover"),
        (
            "ABCDE12345.com.shin1ohno.yebisu.beta",
            later,
            "does not cover",
        ),
        (
            "ABCDE12345.com.shin1ohno.yebisu",
            "2026-12-31T00:00:00Z",
            "expires in -2",
        ),
        ("ABCDE12345.com.shin1ohno.yebisu", "soon", "no expiry"),
    ] {
        let found = of(app, ends);
        assert!(
            matches!(&found, Finding::Bad(why) if why.contains(says) && !why.contains("ABCDE12345")),
            "{app}: {found:?}"
        );
    }
    assert!(matches!(valid("nothing", now), Finding::Bad(_)));
    // A Simulator's bundle and a host test have none.
    assert!(matches!(profile(None), Finding::Open(_)));
    assert!(matches!(
        profile(Some(Path::new("/no/such/bundle"))),
        Finding::Open(_)
    ));
}

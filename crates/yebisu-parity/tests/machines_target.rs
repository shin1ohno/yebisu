//! The SSH target grammar: it accepts and refuses what herdr_ssh::Target does.
use yebisu_parity::machines::{Address, SshTarget};
use yebisu_parity::{Error, Result};

/// The parts of a target the grammar accepts, as (user, host, port, text).
const ACCEPTED: &[(&str, &str, &str, u16, &str)] = &[
    (
        "alice@mac.local",
        "alice",
        "mac.local",
        22,
        "alice@mac.local",
    ),
    (
        "alice@mac.local:2222",
        "alice",
        "mac.local",
        2222,
        "alice@mac.local:2222",
    ),
    // The host is lower-cased, the account name is not.
    (
        "Alice@Mac.LOCAL",
        "Alice",
        "mac.local",
        22,
        "Alice@mac.local",
    ),
    ("a@mac.local.:022", "a", "mac.local", 22, "a@mac.local"),
    ("a@192.0.2.10", "a", "192.0.2.10", 22, "a@192.0.2.10"),
    ("a@[::1]", "a", "::1", 22, "a@[::1]"),
    (
        "a@[2001:DB8::0:1]:1",
        "a",
        "2001:db8::1",
        1,
        "a@[2001:db8::1]:1",
    ),
    (
        "a@[::ffff:192.0.2.1]:65535",
        "a",
        "::ffff:192.0.2.1",
        65535,
        "a@[::ffff:192.0.2.1]:65535",
    ),
    (
        "first.last_1-x@xn--r8jz45g.jp",
        "first.last_1-x",
        "xn--r8jz45g.jp",
        22,
        "first.last_1-x@xn--r8jz45g.jp",
    ),
    // Visible ASCII is allowed in an account name.
    (
        "DOMAIN\\me%h@mac",
        "DOMAIN\\me%h",
        "mac",
        22,
        "DOMAIN\\me%h@mac",
    ),
];

const REFUSED: &[&str] = &[
    "",
    "@",
    "mac.local",
    "@mac.local",
    "a@",
    "a@.",
    "a@:22",
    "a@mac.local..",
    "a@.mac",
    "a@mac..local",
    "a@-mac.local",
    "a@mac-.local",
    "a@mac_book.local",
    "a@mac*.local",
    "a@mac/x",
    "a@b@mac",
    "a@例え.jp",
    "a@mac🖥",
    "a@\u{202e}lacol.cam",
    "ユーザー@mac",
    "-oProxyCommand@mac",
    "user:pass@mac",
    "a@::1",
    "a@fe80::1:22",
    "a@[::1",
    "a@[::1]22",
    "a@[::1]:",
    "a@[::1]]:22",
    "a@[mac.local]",
    "a@[192.0.2.1]",
    "a@[]",
    "a@mac]",
    "a@ma[c",
    "a@[fe80::1%en0]:22",
    "a@mac:0",
    "a@mac:65536",
    "a@mac:",
    "a@mac:+22",
    "a@mac:-1",
    "a@mac:22x",
    "a@mac:22:22",
    "a@mac:２２",
    "a@mac:99999999999999999999",
    "a@mac,evil",
    "a,b@mac",
    "a@mac local",
    " a@mac",
    "a@mac\n",
    "a@mac\u{0}",
    "a@mac\u{3000}",
    "a\u{85}@mac",
    "ssh://a@mac:22",
    "ssh://a@mac",
];

#[test]
fn accepted_targets_are_normalised() -> Result<()> {
    for (text, user, host, port, written) in ACCEPTED {
        let target = SshTarget::parse(text)?;
        assert_eq!(
            (target.user(), target.host(), target.port()),
            (*user, *host, *port),
            "{text}"
        );
        assert_eq!(target.text(), *written, "{text}");
        assert_eq!(SshTarget::parse(&target.text())?, target, "{text}");
    }
    Ok(())
}

#[test]
fn everything_else_is_refused_with_a_reason() {
    for text in REFUSED {
        assert!(
            matches!(SshTarget::parse(text), Err(Error::Target(_))),
            "{text:?} was accepted"
        );
    }
}

#[test]
fn length_limits_are_exact() -> Result<()> {
    let user = "u".repeat(256);
    assert_eq!(SshTarget::parse(&format!("{user}@mac"))?.user(), user);
    assert!(SshTarget::parse(&format!("{user}u@mac")).is_err());

    let label = "x".repeat(63);
    assert!(SshTarget::parse(&format!("a@{label}.local")).is_ok());
    assert!(SshTarget::parse(&format!("a@{label}x.local")).is_err());

    let long = [label.as_str(); 4].join(".");
    let longest = &long[..253];
    assert_eq!(SshTarget::parse(&format!("a@{longest}."))?.host(), longest);
    assert!(SshTarget::parse(&format!("a@{}", &long[..254])).is_err());
    assert!(SshTarget::parse(&"a@".repeat(500_000)).is_err());
    Ok(())
}

#[test]
fn an_address_is_a_target_whose_user_may_be_missing() -> Result<()> {
    let address = Address::parse("Studio.local:2222")?;
    assert_eq!(
        (address.user(), address.host(), address.port()),
        (None, "studio.local", 2222)
    );
    assert_eq!(address.text(), "studio.local:2222");
    assert_eq!(address.target(), None);

    let signed = address.with_user("shin")?;
    assert_eq!(signed.text(), "shin@studio.local:2222");
    assert_eq!(
        signed.target(),
        Some(SshTarget::parse("shin@studio.local:2222")?)
    );
    assert!(address.with_user("新").is_err());
    assert!(address.with_user("a@b").is_err());

    assert_eq!(Address::parse("[::1]:22")?.text(), "[::1]");
    assert_eq!(Address::parse("shin@nas")?.user(), Some("shin"));
    // Without its user, each refused target stays refused, except the one
    // that was only missing a user.
    for text in REFUSED.iter().filter(|text| **text != "mac.local") {
        assert!(Address::parse(text).is_err(), "{text:?} was accepted");
    }
    Ok(())
}

//! Which saved hosts count as one account (herdr-app#1987): only what this
//! iPad pinned and the sign-in name decide.
use super::{
    accounts::Accounts,
    pin_support::{K1, K2, K3, Root, options, save_pinned},
};
use crate::Result;

const LAN: &str = "me@192.0.2.10:22";
const WAN: &str = "me@198.51.100.10:2222";

fn accounts(root: &Root) -> Result<Accounts> {
    let store = root.store();
    Ok(Accounts::read(&store, &store.load_hosts()?))
}

#[test]
fn issue_1987_two_addresses_with_the_same_pinned_keys_are_one_account() -> Result<()> {
    let root = Root::new("accounts-same")?;
    save_pinned(&root, &[(LAN, K1), (WAN, K1)])?;
    let accounts = accounts(&root)?;
    assert!(accounts.same(LAN, WAN) && accounts.same(WAN, LAN));
    assert!(!accounts.same(LAN, LAN), "one address is not two routes");
    Ok(())
}

#[test]
fn issue_1987_another_key_or_user_or_no_trust_is_another_account() -> Result<()> {
    let other_key = "me@203.0.113.1:22";
    let other_user = "guest@192.0.2.10:22";
    let more_keys = "me@203.0.113.2:22";
    let untrusted = "me@203.0.113.3:22";
    let root = Root::new("accounts-other")?;
    save_pinned(&root, &[(LAN, K1), (other_key, K2), (more_keys, K1)])?;
    // One key in common is not enough: this host may prove the other one.
    root.pin("[203.0.113.2]:22", K3)?;
    root.pin("203.0.113.2", K3)?;
    for target in [other_user, untrusted] {
        root.store().save_host(target, None, None, None)?;
    }
    let accounts = accounts(&root)?;
    for host in [other_key, other_user, more_keys, untrusted] {
        assert!(!accounts.same(LAN, host), "{host}");
        assert!(!accounts.same(host, LAN), "{host}");
    }
    assert!(!accounts.same(untrusted, "me@not.saved"));
    // The guest shares the host's name, and so its pins, but not its user.
    assert!(root.store().fingerprints(other_user).is_ok());
    Ok(())
}

#[test]
fn issue_1987_a_host_key_alias_names_the_pins() -> Result<()> {
    let root = Root::new("accounts-alias")?;
    save_pinned(&root, &[(LAN, K1)])?;
    let alias = super::pin_support::Approved::new(&root, "box", K1)?;
    root.store().save_and_trust(
        WAN,
        None,
        &options(&[], Some("box"))?,
        &alias,
        &super::commit::Baseline::Absent,
    )?;
    assert!(accounts(&root)?.same(LAN, WAN));
    Ok(())
}

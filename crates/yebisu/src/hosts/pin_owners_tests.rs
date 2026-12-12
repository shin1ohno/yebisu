//! `orphaned` and `owners` (C1.3) as pure functions.
use super::{
    pin_owners::{orphaned, owners},
    pin_support::{hosts, options, pin_name},
};
use crate::Result;

const DIRECT: &str = "sh1@work-pro.home.local";
const ALIASED: &str = "sh1@100.126.36.47";
const ALIAS: &str = "work-pro.home.local";

#[test]
fn owners_lists_every_target_whose_pin_name_it_is() -> Result<()> {
    let saved = hosts(
        &[DIRECT, ALIASED, "a@mac", "b@mac"],
        &[(ALIASED, options(&[], Some(ALIAS))?)],
    );
    assert_eq!(owners(&saved, &pin_name(ALIAS)?), [DIRECT, ALIASED]);
    assert_eq!(owners(&saved, &pin_name("mac")?), ["a@mac", "b@mac"]);
    assert!(owners(&saved, &pin_name("100.126.36.47")?).is_empty());
    Ok(())
}

#[test]
fn orphaned_is_the_old_and_own_names_less_every_name_still_owned() -> Result<()> {
    let aliased = options(&[], Some(ALIAS))?;
    let before = hosts(&[ALIASED], &[(ALIASED, aliased.clone())]);
    // Removing the alias: the alias loses its only owner.
    let after = hosts(&[ALIASED], &[]);
    let names = |set: std::collections::BTreeSet<herdr_ssh::PinName>| -> Vec<String> {
        set.iter().map(|name| name.as_str().to_owned()).collect()
    };
    assert_eq!(names(orphaned(&before, &after, ALIASED)), [ALIAS]);
    // Deleting the aliased host: its alias and its own name.
    let empty = hosts(&[], &[]);
    assert_eq!(
        names(orphaned(&before, &empty, ALIASED)),
        ["100.126.36.47", ALIAS]
    );
    // A second owner keeps the alias.
    let shared = hosts(&[DIRECT], &[]);
    assert_eq!(
        names(orphaned(&before, &shared, ALIASED)),
        ["100.126.36.47"]
    );
    // A name-only save of a direct host orphans nothing.
    let direct = hosts(&[DIRECT], &[]);
    assert!(orphaned(&direct, &direct, DIRECT).is_empty());
    Ok(())
}

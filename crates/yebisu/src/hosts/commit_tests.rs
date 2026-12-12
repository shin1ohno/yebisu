//! YT-5a to YT-5f: pin ownership (B1) through `Store::{save_host,
//! save_and_trust, delete}` on a fixture root with a real known_hosts file.
//! After every row invariant P holds: every pinned name is the pin name of a
//! saved host. NC-1 to NC-3 remove one step each and show the rows that fail.
use super::{
    commit::Baseline,
    mutants::{self, Mutant},
    pin_support::{Approved, K1, K2, K3, Root, check, options, save_pinned},
    routes,
    ssh_options::SshOptions,
};
use herdr_ssh::Pins;

type Row = Result<(), String>;

fn ok<T>(result: crate::Result<T>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

const DIRECT: &str = "sh1@10.0.0.7";
const ALIASED: &str = "sh1@100.126.36.47";
const WORK_PRO: &str = "sh1@work-pro.home.local";
const ALIAS: &str = "work-pro.home.local";

fn alias_options() -> Result<SshOptions, String> {
    ok(options(&[], Some(ALIAS)))
}

/// 5a (scenario A): setting an alias moves the pin to the alias.
fn row_5a(root: &Root) -> Row {
    ok(save_pinned(root, &[(DIRECT, K1)]))?;
    ok(root.store().save_and_trust(
        DIRECT,
        None,
        &alias_options()?,
        &ok(Approved::new(root, ALIAS, K1))?,
        &Baseline::Saved(SshOptions::default()),
    ))?;
    check(
        ok(root.pinned("10.0.0.7"))?.is_empty(),
        "pins stay under 10.0.0.7",
    )?;
    check(ok(root.pinned(ALIAS))? == [K1], "K1 is not under the alias")?;
    root.oracle()
}

/// 5b: after 5a, Delete forgets both names; a re-Add reads no pins and a
/// new key is trusted (no `PinnedMeanwhile`, no Mismatch dead end).
fn row_5b(root: &Root) -> Row {
    ok(save_pinned(root, &[(DIRECT, K1)]))?;
    ok(root.store().save_and_trust(
        DIRECT,
        None,
        &alias_options()?,
        &ok(Approved::new(root, ALIAS, K1))?,
        &Baseline::Saved(SshOptions::default()),
    ))?;
    ok(root.store().delete(DIRECT, Some(&root.layouts())))?;
    let saved = ok(root.store().load_hosts())?;
    let spec =
        routes::spec(&saved, DIRECT, &SshOptions::default()).map_err(|error| error.to_string())?;
    let unpinned = matches!(ok(root.pins(spec.pin_name()))?, Pins::None);
    ok(root.store().save_and_trust(
        DIRECT,
        None,
        &SshOptions::default(),
        &ok(Approved::new(root, "10.0.0.7", K2))?,
        &Baseline::Absent,
    ))?;
    check(unpinned, "the re-Add would scan Trusted or Changed")?;
    check(
        ok(root.pinned(ALIAS))?.is_empty(),
        "pins stay under the alias",
    )?;
    check(ok(root.pinned("10.0.0.7"))? == [K2], "K2 is not pinned")?;
    root.oracle()
}

/// 5c (scenario B): removing the alias forgets the alias's pins, through
/// `save_and_trust` (new pins under the own name) and through `save_host`
/// (pins already there); a later host of the alias name trusts a new key.
fn row_5c(root: &Root, through_trust: bool) -> Row {
    ok(root.store().save_and_trust(
        ALIASED,
        None,
        &alias_options()?,
        &ok(Approved::new(root, ALIAS, K1))?,
        &Baseline::Absent,
    ))?;
    let baseline = Baseline::Saved(alias_options()?);
    if through_trust {
        ok(root.store().save_and_trust(
            ALIASED,
            None,
            &SshOptions::default(),
            &ok(Approved::new(root, "100.126.36.47", K2))?,
            &baseline,
        ))?;
    } else {
        ok(root.pin("100.126.36.47", K2))?;
        ok(root
            .store()
            .save_host(ALIASED, None, Some(&SshOptions::default()), Some(&baseline)))?;
    }
    check(
        ok(root.pinned(ALIAS))?.is_empty(),
        "pins stay under the alias",
    )?;
    ok(root.store().save_and_trust(
        WORK_PRO,
        None,
        &SshOptions::default(),
        &ok(Approved::new(root, ALIAS, K3))?,
        &Baseline::Absent,
    ))?;
    check(
        ok(root.pinned(ALIAS))? == [K3],
        "the re-keyed K' is not pinned",
    )?;
    root.oracle()
}

/// 5d: changing the alias forgets the old alias's pins.
fn row_5d(root: &Root) -> Row {
    let a = ok(options(&[], Some("a.example")))?;
    ok(root.store().save_and_trust(
        "sh1@10.0.0.9",
        None,
        &a,
        &ok(Approved::new(root, "a.example", K1))?,
        &Baseline::Absent,
    ))?;
    ok(root.store().save_and_trust(
        "sh1@10.0.0.9",
        None,
        &ok(options(&[], Some("b.example")))?,
        &ok(Approved::new(root, "b.example", K2))?,
        &Baseline::Saved(a),
    ))?;
    check(
        ok(root.pinned("a.example"))?.is_empty(),
        "pins stay under a.example",
    )?;
    check(
        ok(root.pinned("b.example"))? == [K2],
        "K2 is not under b.example",
    )?;
    root.oracle()
}

/// 5e: Delete forgets the own name too, where pins were stranded.
fn row_5e(root: &Root) -> Row {
    ok(root.store().save_and_trust(
        DIRECT,
        None,
        &alias_options()?,
        &ok(Approved::new(root, ALIAS, K1))?,
        &Baseline::Absent,
    ))?;
    ok(root.pin("10.0.0.7", K2))?;
    ok(root.store().delete(DIRECT, Some(&root.layouts())))?;
    check(
        ok(root.pinned(ALIAS))?.is_empty(),
        "pins stay under the alias",
    )?;
    check(
        ok(root.pinned("10.0.0.7"))?.is_empty(),
        "stranded pins stay under the own name",
    )?;
    root.oracle()
}

/// 5f: a name with two owners is kept until its last owner goes.
fn row_5f(root: &Root) -> Row {
    let setup = |root: &Root| -> Row {
        ok(root.store().save_and_trust(
            WORK_PRO,
            None,
            &SshOptions::default(),
            &ok(Approved::new(root, ALIAS, K1))?,
            &Baseline::Absent,
        ))?;
        ok(root
            .store()
            .save_host(ALIASED, None, Some(&alias_options()?), None))?;
        Ok(())
    };
    setup(root)?;
    ok(root.store().delete(ALIASED, Some(&root.layouts())))?;
    check(
        ok(root.pinned(ALIAS))? == [K1],
        "K1 went with one of two owners",
    )?;
    ok(root
        .store()
        .save_host(ALIASED, None, Some(&alias_options()?), None))?;
    ok(root.store().delete(WORK_PRO, Some(&root.layouts())))?;
    check(
        ok(root.pinned(ALIAS))? == [K1],
        "K1 went with the direct owner",
    )?;
    ok(root.store().delete(ALIASED, Some(&root.layouts())))?;
    check(
        ok(root.pinned(ALIAS))?.is_empty(),
        "K1 outlived its last owner",
    )?;
    root.oracle()?;
    // Removing the alias keeps the pins the direct host owns.
    let fresh = ok(Root::new("yt5f-alias"))?;
    setup(&fresh)?;
    ok(fresh.store().save_host(
        ALIASED,
        None,
        Some(&SshOptions::default()),
        Some(&Baseline::Saved(alias_options()?)),
    ))?;
    check(ok(fresh.pinned(ALIAS))? == [K1], "K1 went with the alias")?;
    fresh.oracle()
}

fn run(label: &str, row: impl FnOnce(&Root) -> Row) -> Row {
    row(&ok(Root::new(label))?)
}

#[test]
fn yt_5a_an_alias_moves_the_pin() -> Row {
    run("yt5a", row_5a)
}

#[test]
fn yt_5b_delete_and_re_add_has_no_dead_end() -> Row {
    run("yt5b", row_5b)
}

#[test]
fn yt_5c_removing_the_alias_forgets_its_pins() -> Row {
    run("yt5c-trust", |root| row_5c(root, true))?;
    run("yt5c-save", |root| row_5c(root, false))
}

#[test]
fn yt_5d_changing_the_alias_forgets_the_old_one() -> Row {
    run("yt5d", row_5d)
}

#[test]
fn yt_5e_delete_forgets_the_own_name_too() -> Row {
    run("yt5e", row_5e)
}

#[test]
fn yt_5f_two_owners_keep_the_pin() -> Row {
    run("yt5f", row_5f)
}

/// NC-1: without the forget loop 5a, 5b, 5c and 5d fail; 5b on the dead end.
#[test]
fn nc_1_without_the_forget_rows_5a_to_5d_fail() {
    let failed =
        |label: &str, row: fn(&Root) -> Row| mutants::with(Mutant::NoForget, || run(label, row));
    assert_eq!(
        failed("nc1-5a", row_5a),
        Err("pins stay under 10.0.0.7".into())
    );
    assert_eq!(
        failed("nc1-5b", row_5b),
        Err("SSH operation failed: the host's trusted keys changed before confirmation".into())
    );
    assert_eq!(
        failed("nc1-5c", |root| row_5c(root, true)),
        Err("pins stay under the alias".into())
    );
    assert_eq!(
        failed("nc1-5d", row_5d),
        Err("pins stay under a.example".into())
    );
}

/// NC-2: without the own name as a candidate 5e fails.
#[test]
fn nc_2_without_the_own_name_row_5e_fails() {
    assert_eq!(
        mutants::with(Mutant::NoOwnName, || run("nc2-5e", row_5e)),
        Err("stranded pins stay under the own name".into())
    );
}

/// NC-3: forgetting without the owner check fails 5f.
#[test]
fn nc_3_without_the_owner_check_row_5f_fails() {
    assert_eq!(
        mutants::with(Mutant::NoOwnerCheck, || run("nc3-5f", row_5f)),
        Err("K1 went with one of two owners".into())
    );
}

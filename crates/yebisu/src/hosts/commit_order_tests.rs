//! YT-5g to YT-5m and the trust revision of YT-8: the refusals a commit
//! makes before it writes anything, its step order, and the F-4 and F-5
//! rows with their negative controls.
use super::{
    commit::{Baseline, steps},
    mutants::{self, Mutant},
    pin_owners,
    pin_support::{Approved, K1, K2, K3, Root, check, options, save_pinned},
    ssh_options::SshOptions,
};
use crate::host_settings::authority::trust_bumps_on_this_thread as bumps;
use std::fs;

type Row = Result<(), String>;

fn ok<T>(result: crate::Result<T>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

const JUMP: &str = "sh1@pro-dev.home.local";
const BOX: &str = "alex@box.home.local";
const OTHER: &str = "alex@other.home.local";
const DIRECT: &str = "sh1@10.0.0.7";
const ALIAS: &str = "work-pro.home.local";

/// 5g: a jump in use is not deleted; the refusal names its dependants.
#[test]
fn yt_5g_deleting_a_jump_in_use_is_refused() -> Row {
    let root = ok(Root::new("yt5g"))?;
    ok(save_pinned(&root, &[(JUMP, K1)]))?;
    let via_jump = ok(options(&[JUMP], None))?;
    ok(root.store().save_host(BOX, None, Some(&via_jump), None))?;
    ok(root.store().save_host(OTHER, None, Some(&via_jump), None))?;
    let before = ok(fs::read(root.0.join("yebisu-hosts.json")).map_err(Into::into))?;
    let refused = root.store().delete(JUMP, Some(&root.layouts()));
    check(
        refused.err().map(|e| e.to_string())
            == Some(
                "sh1@pro-dev.home.local is a jump for alex@box.home.local, alex@other.home.local. \
                 Remove it from their SSH options first."
                    .into(),
            ),
        "the refusal does not name the dependants",
    )?;
    check(
        ok(fs::read(root.0.join("yebisu-hosts.json")).map_err(Into::into))? == before,
        "the refusal wrote the hosts file",
    )?;
    check(
        ok(root.pinned("pro-dev.home.local"))? == [K1],
        "the jump's pin went",
    )?;
    root.oracle()
}

/// 5h: bump, forget…, write, publish, [trust], bump; no bump where no dial
/// changes; a failing forget still bumps after it.
#[test]
fn yt_5h_the_steps_run_in_order_and_bump_only_when_a_dial_changes() -> Row {
    let root = ok(Root::new("yt5h"))?;
    ok(save_pinned(&root, &[(DIRECT, K1)]))?;
    steps::take();
    let start = bumps();
    ok(root.store().save_and_trust(
        DIRECT,
        None,
        &ok(options(&[], Some(ALIAS)))?,
        &ok(Approved::new(&root, ALIAS, K2))?,
        &Baseline::Saved(SshOptions::default()),
    ))?;
    check(
        steps::take() == ["bump", "forget", "write", "publish", "trust", "bump"],
        "the trust path's steps are out of order",
    )?;
    check(bumps() == start + 2, "the trust path did not bump twice")?;
    // A name-only save changes no dial: no bump.
    ok(root.store().save_with_name(DIRECT, Some("Work")))?;
    check(
        steps::take() == ["write", "publish"],
        "a name-only save bumped",
    )?;
    check(bumps() == start + 2, "a name-only save moved the revision")?;
    // An options write that changes a dial bumps before and after.
    ok(root.store().save_host(JUMP, None, None, None))?;
    steps::take();
    ok(root.store().save_host(
        DIRECT,
        None,
        Some(&ok(options(&[JUMP], Some(ALIAS)))?),
        Some(&Baseline::Saved(ok(options(&[], Some(ALIAS)))?)),
    ))?;
    check(
        steps::take() == ["bump", "write", "publish", "bump"],
        "an options write did not bump around its write",
    )?;
    check(
        bumps() == start + 4,
        "an options write did not move the revision",
    )?;
    // A forget that fails stops before the write and still bumps after it.
    ok(root.store().save_host(BOX, None, None, None))?;
    let known_hosts = root.known_hosts_path();
    ok(fs::remove_file(&known_hosts).map_err(Into::into))?;
    ok(fs::create_dir(&known_hosts).map_err(Into::into))?;
    steps::take();
    check(
        root.store().delete(DIRECT, Some(&root.layouts())).is_err(),
        "the delete succeeded without its forget",
    )?;
    check(
        steps::take() == ["bump", "bump"],
        "a failed forget did not bump after it",
    )?;
    check(
        bumps() == start + 6,
        "a failed forget did not move the revision",
    )?;
    check(
        ok(root.store().load_hosts())?
            .targets
            .iter()
            .any(|t| t == DIRECT),
        "the host went although its pins stayed",
    )
}

/// 5i: a key scanned under another pin name than the save would use is
/// refused; nothing is written and nothing is pinned.
#[test]
fn yt_5i_a_key_under_another_pin_name_is_refused() -> Row {
    let root = ok(Root::new("yt5i"))?;
    let refused = root.store().save_and_trust(
        DIRECT,
        None,
        &SshOptions::default(),
        &ok(Approved::new(&root, ALIAS, K1))?,
        &Baseline::Absent,
    );
    check(
        refused.err().map(|e| e.to_string())
            == Some("The SSH options changed after the scan. Scan again.".into()),
        "the mismatch was not refused",
    )?;
    check(
        !root.0.join("yebisu-hosts.json").exists(),
        "the refusal wrote the hosts file",
    )?;
    check(root.pinned_names().is_empty(), "the refusal pinned a key")
}

/// 5k: an Edit that changes the Host field adds a host and keeps the old
/// one with its pins; only the new target's names are candidates.
#[test]
fn yt_5k_an_edit_to_a_new_target_keeps_the_old_host() -> Row {
    let root = ok(Root::new("yt5k"))?;
    ok(save_pinned(&root, &[(DIRECT, K1)]))?;
    let before = ok(root.store().load_hosts())?;
    ok(root.store().save_and_trust(
        "sh1@10.0.0.8",
        None,
        &ok(options(&[], Some(ALIAS)))?,
        &ok(Approved::new(&root, ALIAS, K2))?,
        &Baseline::Absent,
    ))?;
    let after = ok(root.store().load_hosts())?;
    check(
        after.targets == [DIRECT, "sh1@10.0.0.8"],
        "the old host went",
    )?;
    check(
        ok(root.pinned("10.0.0.7"))? == [K1],
        "the old host's pins went",
    )?;
    let candidates: Vec<String> = pin_owners::orphaned(&before, &after, "sh1@10.0.0.8")
        .iter()
        .map(|name| name.as_str().to_owned())
        .collect();
    check(
        candidates == ["10.0.0.8"],
        "names of the old host are candidates",
    )?;
    root.oracle()
}

/// 5l (F-4): a sign-in that started before an Edit plus Trust is refused
/// when it commits; the Edit and its pins are kept.
fn row_5l(root: &Root) -> Row {
    ok(save_pinned(root, &[(DIRECT, K1)]))?;
    // The orphaned job read its baseline at its start.
    let stale = Baseline::Saved(SshOptions::default());
    ok(root.store().save_and_trust(
        DIRECT,
        None,
        &ok(options(&[], Some(ALIAS)))?,
        &ok(Approved::new(root, ALIAS, K2))?,
        &Baseline::Saved(SshOptions::default()),
    ))?;
    let late = root
        .store()
        .save_host(DIRECT, None, Some(&SshOptions::default()), Some(&stale));
    check(
        late.err().map(|e| e.to_string())
            == Some("The host changed while signing in. Scan again.".into()),
        "the stale commit was not refused",
    )?;
    check(
        ok(root.store().load_hosts())?.options_of(DIRECT) == ok(options(&[], Some(ALIAS)))?,
        "the Edit was reverted",
    )?;
    check(ok(root.pinned(ALIAS))? == [K2], "the Edit's pins went")?;
    root.oracle()
}

#[test]
fn yt_5l_a_stale_job_cannot_revert_an_edit() -> Row {
    row_5l(&ok(Root::new("yt5l"))?)
}

#[test]
fn yt_5l_nc_without_the_baseline_check_the_edit_is_reverted() -> Row {
    let root = ok(Root::new("yt5l-nc"))?;
    let failed = mutants::with(Mutant::NoBaseline, || row_5l(&root));
    check(
        failed == Err("the stale commit was not refused".into()),
        "the NC did not fail for the missing baseline check",
    )?;
    // What the missing check let through: the alias and its pins are gone.
    check(
        ok(root.store().load_hosts())?.options_of(DIRECT) == SshOptions::default(),
        "the NC did not revert the Edit",
    )?;
    check(
        ok(root.pinned(ALIAS))?.is_empty(),
        "the NC kept the Edit's pins",
    )
}

/// 5m (F-5): an offered key pinned for a jump of the pending route is
/// refused before anything is written.
fn row_5m(root: &Root) -> Row {
    ok(save_pinned(root, &[(JUMP, K1)]))?;
    let refused = root.store().save_and_trust(
        BOX,
        None,
        &ok(options(&[JUMP], None))?,
        &ok(Approved::new(root, "box.home.local", K1))?,
        &Baseline::Absent,
    );
    check(
        refused.err().map(|e| e.to_string())
            == Some(
                "sh1@pro-dev.home.local answered with its own key for alex@box.home.local.".into(),
            ),
        "a jump's own key was trusted for the destination",
    )?;
    check(
        ok(root.store().load_hosts())?.targets == [JUMP],
        "the refusal saved the host",
    )?;
    check(
        ok(root.pinned("box.home.local"))?.is_empty(),
        "the refusal pinned the key",
    )?;
    // Positive control: the destination's own key is trusted.
    ok(root.store().save_and_trust(
        BOX,
        None,
        &ok(options(&[JUMP], None))?,
        &ok(Approved::new(root, "box.home.local", K3))?,
        &Baseline::Absent,
    ))?;
    root.oracle()
}

#[test]
fn yt_5m_a_jumps_key_is_not_trusted_for_the_destination() -> Row {
    row_5m(&ok(Root::new("yt5m"))?)
}

#[test]
fn yt_5m_nc_without_the_key_check_the_row_fails() -> Row {
    let root = ok(Root::new("yt5m-nc"))?;
    let failed = mutants::with(Mutant::NoKeyCheck, || row_5m(&root));
    check(
        failed == Err("a jump's own key was trusted for the destination".into()),
        "the NC did not fail for the missing key check",
    )
}

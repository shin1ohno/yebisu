//! Review N2: a revocation that comes while a dial runs. The dial takes its
//! host's epoch before it reads the host's ET setting. A change of the
//! setting (`settings::change`), the host's removal (`settings::forget`) or
//! other credential or trust revisions that come after that, while the ET
//! start runs, end the session the dial started when it registers: it is
//! killed, never registered, never reconnects, and the dial takes SSH. A
//! session registered before the change is ended by it as before, and the
//! next dial registers again. NC `EtRegistersRevoked`: a dial that
//! registers without the check, as before, carries the revoked session.
use super::{
    destination::{Destination, HostEt, Limit},
    registry::{self, Revisions},
    seam::{Bootstrap, Duplex, Start},
    settings,
    test_support::{FakeClient, FakeLink, FakeRevisions},
    transport::{Dialed, Env, Host, dial},
};
use crate::hosts::mutants::{self, Mutant};
use std::{
    cell::Cell,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const COMMAND: &str = "hc connect space";
const REVISIONS: Revisions = (1, 2);
const SSH: &str = "ssh stream";

fn generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 45);
    NEXT.fetch_add(1, Ordering::AcqRel)
}

fn tailnet(_: &Destination) -> io::Result<Vec<SocketAddr>> {
    Ok(vec![SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::new(100, 70, 1, 4),
        2022,
    ))])
}

fn setting(destination: &str, limit: Limit) -> HostEt {
    let parsed =
        Destination::parse(destination).unwrap_or_else(|error| panic!("{destination}: {error:?}"));
    HostEt::at(parsed, limit)
}

/// A settings directory of the test's own, with `target` saved as the dials
/// below read it.
fn saved(name: &str, target: &str) -> Result<PathBuf, String> {
    let root = std::env::temp_dir().join(format!(
        "yebisu-et-revocation-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    settings::change(
        &root,
        target,
        Some(setting("box.tail.ts.net", Limit::Tailscale)),
    )
    .map_err(|error| format!("save: {error}"))?;
    Ok(root)
}

/// One dial of `target`, with a tailnet destination of the row's own (not
/// read back from the file), as the link `generation`, its epoch and
/// revisions taken before it, as `core/transport.rs` takes them before it
/// reads the setting: what it produced, and how often it dialed SSH.
fn dial_once(
    target: &str,
    client: &FakeClient,
    revisions: &FakeRevisions,
    generation: u64,
) -> (crate::Result<Dialed<&'static str>>, u32) {
    let host = Host {
        target,
        epoch: registry::epoch(target),
        et: Some(setting("box.tail.ts.net", Limit::Tailscale)),
        jumps: false,
        history_qa: false,
    };
    let current = revisions.reader();
    let now = current();
    let client: &dyn Start = client;
    let env = Env {
        client: Some(client),
        resolve: &tailnet,
        revisions: now,
        current,
    };
    let bootstrap: Bootstrap =
        Box::new(|_: &str| Ok(Box::new(io::Cursor::new(Vec::new())) as Box<dyn Duplex>));
    let ssh_dials = Cell::new(0);
    let dialed = registry::dialing(generation, || {
        dial(&host, COMMAND, env, bootstrap, || {
            ssh_dials.set(ssh_dials.get() + 1);
            Ok(SSH)
        })
    });
    (dialed, ssh_dials.get())
}

/// The row. A session of `target` registers first. Then a dial runs while
/// `revoke` comes inside its ET start: that dial's session is killed and
/// never registered, its watch refuses to reconnect, and the dial takes
/// SSH; the earlier session ends too (`revoke` itself ends it when it
/// revokes the host, its next check when it changes the revisions). The
/// dial after that registers again.
fn ends_at_registration(
    target: &str,
    revisions: &FakeRevisions,
    revoke: impl FnOnce() + Send + 'static,
) -> Result<(), String> {
    let earlier = FakeLink::new(true);
    let earlier_generation = generation();
    let (first, _) = dial_once(
        target,
        &FakeClient::new(earlier.clone(), false),
        revisions,
        earlier_generation,
    );
    if !matches!(first, Ok(Dialed::Et(_))) || registry::carried(earlier_generation).is_none() {
        return Err("the earlier dial did not register".into());
    }
    let dialing = FakeLink::new(true);
    let client = FakeClient::new(dialing.clone(), false);
    client.meanwhile(revoke);
    let dialing_generation = generation();
    let (dialed, ssh_dials) = dial_once(target, &client, revisions, dialing_generation);
    if !matches!(dialed, Ok(Dialed::Ssh(SSH))) {
        return Err("the revoked session carried the dial".into());
    }
    if ssh_dials != 1 || dialing.kills() != 1 {
        return Err(format!(
            "{ssh_dials} SSH dials, {} kills of the revoked session",
            dialing.kills()
        ));
    }
    if registry::carried(dialing_generation).is_some() {
        return Err("the revoked session was registered".into());
    }
    if client.watch().is_none_or(|watch| watch.may_reconnect()) {
        return Err("the revoked session may reconnect".into());
    }
    // A session registered before the change ends as before: the
    // revocation killed it, or its check does now.
    let ended = registry::carried(earlier_generation).is_none_or(|carried| !carried.check());
    if !ended || earlier.kills() != 1 {
        return Err(format!(
            "the earlier session went on ({} kills)",
            earlier.kills()
        ));
    }
    let after = FakeLink::new(true);
    let after_generation = generation();
    let (next, _) = dial_once(
        target,
        &FakeClient::new(after, false),
        revisions,
        after_generation,
    );
    if !matches!(next, Ok(Dialed::Et(_))) || registry::carried(after_generation).is_none() {
        return Err("the dial after the change did not register".into());
    }
    drop(first);
    Ok(())
}

/// The row for a change of `target`'s setting while it dials: no limit
/// saved through `settings::change`, as Save transport does. A change that
/// does not save panics, so a negative control cannot pass on it.
fn changed_while_dialing(name: &str, target: &'static str) -> Result<(), String> {
    let root = saved(name, target)?;
    let revisions = FakeRevisions::new(REVISIONS);
    ends_at_registration(target, &revisions, move || {
        settings::change(&root, target, Some(setting("box.tail.ts.net", Limit::Any)))
            .unwrap_or_else(|error| panic!("change: {error}"));
    })
}

#[test]
fn n2_a_setting_changed_while_dialing_ends_the_session_at_registration() {
    assert_eq!(
        changed_while_dialing("change", "revocation-change@invalid.test"),
        Ok(())
    );
}

#[test]
fn n2_nc_registering_without_the_check_fails_the_change_row() {
    assert_eq!(
        mutants::with(Mutant::EtRegistersRevoked, || changed_while_dialing(
            "change-nc",
            "revocation-change-nc@invalid.test"
        )),
        Err("the revoked session carried the dial".into())
    );
}

/// The row for `target`'s removal while it dials (`settings::forget`, as
/// the Hosts sheet's delete does). A removal that does not save panics.
fn removed_while_dialing(name: &str, target: &'static str) -> Result<(), String> {
    let root = saved(name, target)?;
    let revisions = FakeRevisions::new(REVISIONS);
    ends_at_registration(target, &revisions, move || {
        settings::forget(&root, target);
        assert!(
            settings::host_in(&root, target).is_none(),
            "the removal was not saved"
        );
    })
}

#[test]
fn n2_a_host_removed_while_dialing_ends_the_session_at_registration() {
    assert_eq!(
        removed_while_dialing("remove", "revocation-remove@invalid.test"),
        Ok(())
    );
}

#[test]
fn n2_nc_registering_without_the_check_fails_the_removal_row() {
    assert_eq!(
        mutants::with(Mutant::EtRegistersRevoked, || removed_while_dialing(
            "remove-nc",
            "revocation-remove-nc@invalid.test"
        )),
        Err("the revoked session carried the dial".into())
    );
}

/// The row for other credential or trust revisions while `target` dials: a
/// pin or the device key changed.
fn revised_while_dialing(target: &str) -> Result<(), String> {
    let revisions = FakeRevisions::new(REVISIONS);
    let revised = revisions.clone();
    ends_at_registration(target, &revisions, move || {
        revised.set(Some((1, 3)));
    })
}

#[test]
fn n2_revisions_changed_while_dialing_end_the_session_at_registration() {
    assert_eq!(
        revised_while_dialing("revocation-revised@invalid.test"),
        Ok(())
    );
}

#[test]
fn n2_nc_registering_without_the_check_fails_the_revisions_row() {
    assert_eq!(
        mutants::with(Mutant::EtRegistersRevoked, || revised_while_dialing(
            "revocation-revised-nc@invalid.test"
        )),
        Err("the revoked session carried the dial".into())
    );
}
